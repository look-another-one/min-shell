use super::{
    Event, Tx,
    view::{Osd, icon},
};
use crate::supervise;
use std::{
    error::Error,
    fs,
    io::{BufRead, BufReader},
    path::PathBuf,
    process::{Command, Stdio},
    thread,
    time::Duration,
};

fn osd(tx: &Tx, osd: Osd) {
    let _ = tx.unbounded_send(Event::Osd(osd));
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
    supervise::spawn("osd audio", move || {
        audio(t.clone());
        Ok(())
    });
    let t = tx.clone();
    supervise::spawn("osd sysfs", move || {
        sysfs(t.clone());
        Ok(())
    });
    supervise::spawn("osd power profile", move || profile(&tx));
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

/// The PipeWire description of a default device, e.g. "Built-in Audio Analog Stereo".
fn device(target: &str, fallback: &str) -> String {
    Command::new("wpctl")
        .args(["inspect", target])
        .env("LC_ALL", "C")
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout).lines().find_map(|l| {
                let v = l
                    .trim_start_matches(['*', ' ', '\t'])
                    .strip_prefix("node.description = ")?;
                Some(v.trim_matches('"').to_string())
            })
        })
        .unwrap_or_else(|| fallback.into())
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
        // read the current state, also after PipeWire restarts
        crate::bar::audio_changed();
        if let Ok(mut child) = child {
            let lines = BufReader::new(child.stdout.take().unwrap()).lines();
            for line in lines.map_while(Result::ok) {
                // Ignore "client" events, which our own wpctl calls create.
                if !["on sink #", "on source #", "on server"]
                    .iter()
                    .any(|k| line.contains(k))
                {
                    continue;
                }
                // also covers mute keys and other mixers
                crate::bar::audio_changed();
                if changed(&mut sink, volume(SINK))
                    && let Some((v, muted)) = sink
                {
                    let device = device(SINK, "Speakers");
                    osd(
                        &tx,
                        if muted {
                            Osd::Muted {
                                icon: icon::VOLUME_OFF,
                                device,
                            }
                        } else {
                            Osd::Level {
                                icon: icon::VOLUME,
                                percent: v,
                                device,
                            }
                        },
                    );
                }
                let old_muted = mic.map(|m| m.1);
                if changed(&mut mic, volume(SOURCE))
                    && old_muted != mic.map(|m| m.1)
                    && let Some((v, muted)) = mic
                {
                    let device = device(SOURCE, "Microphone");
                    osd(
                        &tx,
                        if muted {
                            Osd::Muted {
                                icon: icon::MIC_OFF,
                                device,
                            }
                        } else {
                            Osd::Level {
                                icon: icon::MIC,
                                percent: v,
                                device,
                            }
                        },
                    );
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
    let ac = of_type("Mains");
    let (mut bright, mut plugged) = (None, None);

    loop {
        let pct = backlight.as_ref().and_then(|b| {
            let now: f32 = read(b.join("brightness"))?.parse().ok()?;
            let max: f32 = read(b.join("max_brightness"))?.parse().ok()?;
            if max <= 0. {
                return None;
            }
            Some((now * 100. / max).round() as u32)
        });
        if changed(&mut bright, pct)
            && let Some(percent) = bright
        {
            osd(
                &tx,
                Osd::Level {
                    icon: icon::BRIGHTNESS,
                    percent,
                    device: "Built-in display".into(),
                },
            );
        }

        let online = ac.as_ref().and_then(|p| read(p.join("online")));
        if changed(&mut plugged, online) {
            osd(
                &tx,
                if plugged.as_deref() == Some("1") {
                    Osd::Status {
                        icon: icon::PLUG,
                        text: "Plug in".into(),
                    }
                } else {
                    Osd::Status {
                        icon: icon::BATTERY,
                        text: "On battery".into(),
                    }
                },
            );
        }
        thread::sleep(Duration::from_millis(200));
    }
}

/// Sleeps until D-Bus says the profile changed.
fn profile(tx: &Tx) -> Result<(), Box<dyn Error>> {
    let bus = zbus::blocking::Connection::system()?;
    let proxy = zbus::blocking::Proxy::new(
        &bus,
        "net.hadess.PowerProfiles",
        "/net/hadess/PowerProfiles",
        "net.hadess.PowerProfiles",
    )?;
    // subscribe before the first read, so no change slips in between
    let changes = proxy.receive_property_changed::<String>("ActiveProfile");
    let mut last = proxy.get_property::<String>("ActiveProfile").ok();
    for change in changes {
        if changed(&mut last, change.get().ok()) {
            let (glyph, text) = match last.as_deref() {
                Some("power-saver") => (icon::LEAF, "Power Saver".to_string()),
                Some("balanced") => (icon::SCALE, "Balanced".to_string()),
                Some("performance") => (icon::BOLT, "Performance".to_string()),
                other => (icon::BOLT, other.unwrap_or("?").to_string()),
            };
            osd(tx, Osd::Status { icon: glyph, text });
        }
    }
    Ok(())
}
