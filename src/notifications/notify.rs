//! The `org.freedesktop.Notifications` service: turns what apps send into `Incoming`, and
//! sends `NotificationClosed` and `ActionInvoked` back to the app that owns a notification.

use super::{Event, Incoming, Reason, Signal, Tx, Urgency, text};
use freedesktop_desktop_entry::{Iter, default_paths, get_languages_from_env};
use image::RgbaImage;
use std::{collections::HashMap, path::PathBuf, time::Duration};
use zbus::{message::Header, zvariant::OwnedValue};

const PATH: &str = "/org/freedesktop/Notifications";
const NAME: &str = "org.freedesktop.Notifications";

/// Strings from apps are cut here, so one cannot flood the screen or the process.
const MAX_TEXT: usize = 1024;
/// A picture bigger than this is shrunk, since a toast shows it at 40 pixels.
const MAX_IMAGE: u32 = 128;
/// Pictures with more pixels per side than this are not even read.
const HUGE_IMAGE: i32 = 4096;
/// Buttons that fit on a toast.
const MAX_ACTIONS: usize = 6;

/// What a desktop entry tells us about an app.
#[derive(Clone)]
struct App {
    name: String,
    icon: Option<String>,
}

struct Server {
    tx: Tx,
    last_id: u32,
    theme: String,
    /// lowercase desktop file id -> entry, read on the first notification
    apps: Option<HashMap<String, App>>,
}

impl Server {
    fn app(&mut self, key: &str) -> Option<App> {
        let apps = self.apps.get_or_insert_with(read_apps);
        let key = key.trim_end_matches(".desktop");
        let key = key.rsplit('/').next().unwrap_or(key).to_lowercase();
        // `org.telegram.desktop` may be listed as plain `telegram`
        apps.get(&key)
            .or_else(|| key.rsplit('.').next().and_then(|last| apps.get(last)))
            .cloned()
    }

    /// The sender's icon: an image file hint, the `app_icon` argument (name or path),
    /// then the desktop entry's icon and finally names to try in the theme.
    fn icon(&mut self, names: &[Option<&str>]) -> Option<PathBuf> {
        names
            .iter()
            .flatten()
            .map(|name| name.strip_prefix("file://").unwrap_or(name))
            .filter(|name| !name.is_empty())
            .find_map(|name| {
                crate::launcher::find_icon(name, &self.theme)
                    .or_else(|| crate::launcher::find_icon(&name.to_lowercase(), &self.theme))
            })
    }
}

fn read_apps() -> HashMap<String, App> {
    let locales = get_languages_from_env();
    let mut apps = HashMap::new();
    for e in Iter::new(default_paths()).entries(Some(&locales)) {
        let Some(name) = e.name(&locales) else {
            continue;
        };
        // the first file wins, so ~/.local/share overrides system entries
        apps.entry(e.appid.to_lowercase()).or_insert_with(|| App {
            name: name.to_string(),
            icon: e.icon().map(str::to_string),
        });
    }
    apps
}

fn hint<'a>(hints: &'a HashMap<String, OwnedValue>, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|k| hints.get(*k))
        .and_then(|v| v.downcast_ref::<&str>().ok())
}

/// The `image-data` hint: width, height, row stride, alpha, bits per sample, channels, pixels.
/// Returned as BGRA, the order GPUI draws.
fn pixels(hints: &HashMap<String, OwnedValue>) -> Option<RgbaImage> {
    let value = ["image-data", "image_data", "icon_data"]
        .iter()
        .find_map(|k| hints.get(*k))?;
    let (w, h, stride, alpha, bits, channels, data) =
        <(i32, i32, i32, bool, i32, i32, Vec<u8>)>::try_from(&**value).ok()?;
    if bits != 8 || !(3..=4).contains(&channels) || !(1..=HUGE_IMAGE).contains(&w) {
        return None;
    }
    if !(1..=HUGE_IMAGE).contains(&h) || stride < w * channels {
        return None;
    }
    let (w, h, stride, channels) = (w as usize, h as usize, stride as usize, channels as usize);
    if data.len() < stride * (h - 1) + w * channels {
        return None;
    }

    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for p in data[y * stride..][..w * channels].chunks_exact(channels) {
            let a = if alpha && channels == 4 { p[3] } else { 255 };
            out.extend_from_slice(&[p[2], p[1], p[0], a]);
        }
    }
    let image = RgbaImage::from_raw(w as u32, h as u32, out)?;
    if w.max(h) as u32 <= MAX_IMAGE {
        return Some(image);
    }
    let scale = MAX_IMAGE as f32 / w.max(h) as f32;
    let (nw, nh) = ((w as f32 * scale) as u32, (h as f32 * scale) as u32);
    Some(image::imageops::thumbnail(&image, nw.max(1), nh.max(1)))
}

/// Pairs of key and label; a button without a label is still a button.
fn actions(list: Vec<String>) -> Vec<(String, String)> {
    list.chunks_exact(2)
        .filter(|p| !p[0].is_empty())
        .take(MAX_ACTIONS)
        .map(|p| {
            let label = if p[1].trim().is_empty() {
                "Action"
            } else {
                &p[1]
            };
            (p[0].clone(), text::clip(label, 64))
        })
        .collect()
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Server {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &mut self,
        #[zbus(header)] header: Header<'_>,
        app: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        list: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        expire_timeout: i32,
    ) -> u32 {
        let id = if replaces_id != 0 {
            replaces_id
        } else {
            self.last_id += 1;
            self.last_id
        };
        let urgency = match hints.get("urgency").and_then(|v| v.downcast_ref::<u8>().ok()) {
            Some(0) => Urgency::Low,
            Some(2) => Urgency::Critical,
            _ => Urgency::Normal,
        };
        // 0 = never expire, -1 = server default.
        let timeout = match expire_timeout {
            0 => None,
            ms if ms > 0 => Some(Duration::from_millis(ms as u64)),
            _ if urgency == Urgency::Critical => None,
            _ => Some(Duration::from_secs(5)),
        };

        let entry_id = hint(&hints, &["desktop-entry"]);
        let entry = entry_id
            .and_then(|e| self.app(e))
            .or_else(|| self.app(&app));
        // a file given by the sender, such as a screenshot, is the picture itself
        let file = hint(&hints, &["image-path", "image_path"])
            .map(|p| p.strip_prefix("file://").unwrap_or(p));
        let photo = file.is_some_and(|p| p.starts_with('/') && std::path::Path::new(p).is_file());
        let entry_icon = entry.as_ref().and_then(|e| e.icon.as_deref());
        let icon = self.icon(&[
            file,
            Some(app_icon.as_str()),
            entry_icon,
            entry_id,
            Some(app.as_str()),
        ]);
        let app = match entry {
            Some(e) => e.name,
            None => text::pretty(&app),
        };

        let incoming = Incoming {
            id,
            sender: header.sender().map(|s| s.to_string()).unwrap_or_default(),
            app: text::clip(&app, 128),
            summary: text::clip(&summary, MAX_TEXT),
            body: text::plain(&text::clip(&body, MAX_TEXT)),
            actions: actions(list),
            urgency,
            timeout,
            photo: photo && icon.is_some(),
            icon,
            image: pixels(&hints),
            bypass_dnd: false,
        };
        let _ = self.tx.unbounded_send(Event::Notify(incoming));
        id
    }

    fn close_notification(&mut self, id: u32) {
        let _ = self.tx.unbounded_send(Event::Close(id, Reason::Called));
    }

    fn get_capabilities(&self) -> Vec<String> {
        // body markup is not advertised: it is stripped, so apps may as well send plain text
        vec!["actions".into(), "body".into(), "persistence".into()]
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        (
            "min-shell".into(),
            "humen".into(),
            "0.1.0".into(),
            "1.2".into(),
        )
    }
}

pub fn serve(tx: Tx) -> zbus::Result<zbus::blocking::Connection> {
    let theme = freedesktop_icons::default_theme_gtk().unwrap_or_else(|| "hicolor".into());
    zbus::blocking::connection::Builder::session()?
        .serve_at(
            PATH,
            Server {
                tx,
                last_id: 0,
                theme,
                apps: None,
            },
        )?
        .name(NAME)?
        .build()
}

/// Tells the app that owns a notification what happened to it. The signal goes to that app
/// alone: others must not see (and act on) the fate of notifications they never sent.
pub fn emit(conn: &zbus::blocking::Connection, signal: &Signal) -> zbus::Result<()> {
    let to = Some(signal.to.as_str());
    match &signal.what {
        super::What::Closed(reason) => {
            conn.emit_signal(to, PATH, NAME, "NotificationClosed", &(signal.id, *reason as u32))
        }
        super::What::Action(key) => {
            conn.emit_signal(to, PATH, NAME, "ActionInvoked", &(signal.id, key.as_str()))
        }
    }
}
