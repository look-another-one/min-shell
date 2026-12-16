use super::{Event, Tx};
use std::{
    fs,
    io::{BufRead, BufReader},
    path::PathBuf,
    process::{Command, Stdio},
    thread,
    time::Duration,
};

fn osd(tx: &Tx, label: String, value: Option<f32>) {
    let _ = tx.unbounded_send(Event::Osd { label, value });
}

/// Stores `new` and returns true only for a real change (not the first reading).
fn changed<T: PartialEq>(last: &mut Option<T>, new: Option<T>) -> bool {
    if new.is_none() || *last == new {
        return false;
    }
    let had = last.is_some();
    *last = new;
    had
}

pub fn spawn(tx: Tx) {
    let t = tx.clone();
    thread::spawn(move || audio(t));
    let t = tx.clone();
    thread::spawn(move || sysfs(t));
    thread::spawn(move || profile(tx));
}

/// (volume in percent, muted)
fn volume(target: &str) -> Option<(u32, bool)> {
    let out = Command::new("wpctl")
        .args(["get-volume", target])
        .env("LC_ALL", "C")
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    let v: f32 = s.split_whitespace().nth(1)?.parse().ok()?;
    Some(((v * 100.).round() as u32, s.contains("MUTED")))
}

fn audio(tx: Tx) {
    const SINK: &str = "@DEFAULT_AUDIO_SINK@";
    const SOURCE: &str = "@DEFAULT_AUDIO_SOURCE@";
    loop {
        let (mut sink, mut mic) = (volume(SINK), volume(SOURCE));
        let child = Command::new("pactl")
            .arg("subscribe")
            .env("LC_ALL", "C")
            .stdout(Stdio::piped())
            .spawn();
        if let Ok(mut child) = child {
            let lines = BufReader::new(child.stdout.take().unwrap()).lines();
            for line in lines.map_while(Result::ok) {
                // Ignore "client" events, which our own wpctl calls create.
                if !["on sink #", "on source #", "on server"].iter().any(|k| line.contains(k)) {
                    continue;
                }
                if changed(&mut sink, volume(SINK)) {
                    let (v, muted) = sink.unwrap();
                    let label = if muted { "Speaker muted".into() } else { format!("Volume {v}%") };
                    osd(&tx, label, Some(if muted { 0. } else { v as f32 / 100. }));
                }
                let old_muted = mic.map(|m| m.1);
                if changed(&mut mic, volume(SOURCE)) && old_muted != mic.map(|m| m.1) {
                    let muted = mic.unwrap().1;
                    osd(&tx, if muted { "Mic muted" } else { "Mic unmuted" }.into(), None);
                }
            }
            let _ = child.wait();
        }
        thread::sleep(Duration::from_secs(2)); // PipeWire restarted
    }
}

fn read(path: PathBuf) -> Option<String> {
    Some(fs::read_to_string(path).ok()?.trim().to_string())
}

fn entries(dir: &str) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default()
}

fn sysfs(tx: Tx) {
    let backlight = entries("/sys/class/backlight").into_iter().next();
    let supplies = entries("/sys/class/power_supply");
    let of_type = |kind: &str| {
        supplies
            .iter()
            .find(|p| read(p.join("type")).as_deref() == Some(kind))
            .cloned()
    };
    let (ac, battery) = (of_type("Mains"), of_type("Battery"));
    let (mut bright, mut plugged) = (None, None);

    loop {
        let pct = backlight.as_ref().and_then(|b| {
            let now: f32 = read(b.join("brightness"))?.parse().ok()?;
            let max: f32 = read(b.join("max_brightness"))?.parse().ok()?;
            Some((now * 100. / max).round() as u32)
        });
        if changed(&mut bright, pct) {
            let v = bright.unwrap();
            osd(&tx, format!("Brightness {v}%"), Some(v as f32 / 100.));
        }

        let online = ac.as_ref().and_then(|p| read(p.join("online")));
        if changed(&mut plugged, online) {
            let cap: Option<u32> = battery
                .as_ref()
                .and_then(|p| read(p.join("capacity"))?.parse().ok());
            let state = if plugged.as_deref() == Some("1") { "Charger connected" } else { "On battery" };
            match cap {
                Some(c) => osd(&tx, format!("{state} · {c}%"), Some(c as f32 / 100.)),
                None => osd(&tx, state.into(), None),
            }
        }
        thread::sleep(Duration::from_millis(200));
    }
}

fn profile(tx: Tx) {
    let proxy = zbus::blocking::Connection::system().and_then(|c| {
        zbus::blocking::Proxy::new(
            &c,
            "net.hadess.PowerProfiles",
            "/net/hadess/PowerProfiles",
            "net.hadess.PowerProfiles",
        )
    });
    let Ok(proxy) = proxy else { return };
    let mut last = None;
    loop {
        let now = proxy.get_property::<String>("ActiveProfile").ok();
        if changed(&mut last, now) {
            osd(&tx, format!("Power profile: {}", last.as_deref().unwrap_or("?")), None);
        }
        thread::sleep(Duration::from_millis(500));
    }
}
