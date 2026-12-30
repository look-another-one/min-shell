//! Clock and system readings, sampled once a second.

use super::Msg;
use crate::supervise;
use futures::channel::mpsc::UnboundedSender;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
    thread::{self, Thread},
    time::Duration,
};

#[derive(Clone, Default, PartialEq)]
pub struct Stats {
    pub time: String,
    pub date: String,
    pub cpu: u32,
    pub ram: u32,
    pub temp: Option<u32>,
    /// (percent, on charger)
    pub battery: Option<(u32, bool)>,
    pub wifi: bool,
    pub ethernet: bool,
    pub bluetooth: bool,
    pub bluetooth_connected: bool,
    /// A program holds a video device directly, bypassing PipeWire.
    pub camera: bool,
}

fn read(path: impl AsRef<Path>) -> Option<String> {
    Some(fs::read_to_string(path).ok()?.trim().to_string())
}

fn entries(dir: &str) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default()
}

/// ("1:48 PM", "Tue 15 Dec") in local time.
fn clock() -> (String, String) {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    // SAFETY: localtime_r only writes to `tm`, and an all-zero `tm` is valid
    let tm = unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut tm);
        tm
    };
    let hour = match tm.tm_hour % 12 {
        0 => 12,
        h => h,
    };
    let half = if tm.tm_hour < 12 { "AM" } else { "PM" };
    (
        format!("{hour}:{:02} {half}", tm.tm_min),
        format!(
            "{} {} {}",
            DAYS[tm.tm_wday as usize], tm.tm_mday, MONTHS[tm.tm_mon as usize]
        ),
    )
}

/// (busy, total) jiffies since boot.
fn cpu_times() -> Option<(u64, u64)> {
    let stat = fs::read_to_string("/proc/stat").ok()?;
    // user nice system idle iowait irq softirq steal
    let v: Vec<u64> = stat
        .lines()
        .next()?
        .split_whitespace()
        .skip(1)
        .take(8)
        .filter_map(|n| n.parse().ok())
        .collect();
    let total: u64 = v.iter().sum();
    let idle = v.get(3)?.checked_add(*v.get(4)?)?;
    Some((total.checked_sub(idle)?, total))
}

fn ram() -> Option<u32> {
    let info = fs::read_to_string("/proc/meminfo").ok()?;
    let kb = |key: &str| -> Option<u64> {
        info.lines()
            .find_map(|l| l.strip_prefix(key))?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    };
    let total = kb("MemTotal:").filter(|&t| t > 0)?;
    Some((total.checked_sub(kb("MemAvailable:")?)? * 100 / total) as u32)
}

/// The CPU sensor: k10temp on AMD, coretemp on Intel.
fn cpu_sensor() -> Option<PathBuf> {
    entries("/sys/class/hwmon")
        .into_iter()
        .find(|p| {
            matches!(
                read(p.join("name")).as_deref(),
                Some("k10temp" | "coretemp")
            )
        })
        .map(|p| p.join("temp1_input"))
}

fn battery() -> Option<(u32, bool)> {
    let supply = entries("/sys/class/power_supply").into_iter().find(|p| {
        read(p.join("type")).as_deref() == Some("Battery")
            // mice and headsets report batteries too
            && read(p.join("scope")).as_deref() != Some("Device")
    })?;
    let percent = read(supply.join("capacity"))?.parse().ok()?;
    let plugged = read(supply.join("status")).is_some_and(|s| s != "Discharging");
    Some((percent, plugged))
}

/// (wifi connected, cable connected)
fn network() -> (bool, bool) {
    let (mut wifi, mut ethernet) = (false, false);
    for p in entries("/sys/class/net") {
        // virtual interfaces (lo, docker, VPN) have no device link
        if !p.join("device").exists() || read(p.join("operstate")).as_deref() != Some("up") {
            continue;
        }
        if p.join("wireless").exists() {
            wifi = true;
        } else {
            ethernet = true;
        }
    }
    (wifi, ethernet)
}

fn bluetooth() -> bool {
    entries("/sys/class/rfkill").iter().any(|p| {
        read(p.join("type")).as_deref() == Some("bluetooth")
            && read(p.join("soft")).as_deref() == Some("0")
            && read(p.join("hard")).as_deref() == Some("0")
    })
}

/// The kernel lists every live link next to its adapter, as "hci0:<handle>".
fn bluetooth_connected() -> bool {
    entries("/sys/class/bluetooth").iter().any(|p| {
        p.file_name()
            .is_some_and(|n| n.to_string_lossy().contains(':'))
    })
}

fn muted() -> bool {
    Command::new("wpctl")
        .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
        .env("LC_ALL", "C")
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("MUTED"))
}

/// Browsers and many apps open /dev/video* themselves, so PipeWire never sees them.
fn camera_open() -> bool {
    entries("/proc").iter().any(|process| {
        // unreadable for other users' processes, which are skipped
        let Ok(fds) = fs::read_dir(process.join("fd")) else {
            return false;
        };
        let holds_video = fds.flatten().any(|fd| {
            fs::read_link(fd.path())
                .is_ok_and(|t| t.to_string_lossy().starts_with("/dev/video"))
        });
        // the PipeWire daemons are brokers: their clients show up as links
        holds_video
            && read(process.join("comm"))
                .is_some_and(|c| !c.contains("pipewire") && !c.contains("wireplumber"))
    })
}

static AUDIO: OnceLock<Thread> = OnceLock::new();

/// Makes the speaker icon update now instead of at the next poll.
pub fn audio_changed() {
    if let Some(watcher) = AUDIO.get() {
        watcher.unpark();
    }
}

/// Speaker mute, on its own thread so it can be woken without resampling the rest.
fn spawn_mute(tx: UnboundedSender<Msg>) {
    supervise::spawn("speaker mute", move || {
        AUDIO.get_or_init(thread::current);
        while tx.unbounded_send(Msg::Muted(muted())).is_ok() {
            // sleeps until the audio watcher or a bar click calls audio_changed
            thread::park();
        }
        Ok(())
    });
}

pub fn spawn(tx: UnboundedSender<Msg>) {
    spawn_mute(tx.clone());
    supervise::spawn("stats", move || {
        let sensor = cpu_sensor();
        let mut last = cpu_times().unwrap_or_default();
        let mut stats = Stats::default();
        let mut held = false;
        for tick in 0u64.. {
            (stats.time, stats.date) = clock();
            // small sysfs reads, worth doing every second
            (stats.wifi, stats.ethernet) = network();
            stats.bluetooth = bluetooth();
            stats.bluetooth_connected = bluetooth_connected();
            // cheap, but no need to jitter every second
            if tick % 2 == 0 {
                let now = cpu_times().unwrap_or(last);
                let total = now.1.saturating_sub(last.1).max(1);
                stats.cpu = (now.0.saturating_sub(last.0) * 100 / total) as u32;
                last = now;
                stats.ram = ram().unwrap_or(0);
                stats.temp = sensor
                    .as_ref()
                    .and_then(|p| read(p)?.parse::<u32>().ok())
                    .map(|milli| milli / 1000);
                stats.battery = battery();
                // two samples in a row, so a quick capability probe does not show
                let open = camera_open();
                stats.camera = open && held;
                held = open;
            }
            if tx.unbounded_send(Msg::Stats(stats.clone())).is_err() {
                break;
            }
            thread::sleep(Duration::from_secs(1));
        }
        Ok(())
    });
}
