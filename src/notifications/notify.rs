use super::{Event, Note, Tx};
use std::{collections::HashMap, path::PathBuf, time::Duration};
use zbus::zvariant::OwnedValue;

struct Server {
    tx: Tx,
    last_id: u32,
    theme: String,
}

impl Server {
    /// The sender's icon: an image hint, the `app_icon` argument (name or path),
    /// the desktop entry or finally the app name.
    fn icon(
        &self,
        app: &str,
        app_icon: &str,
        hints: &HashMap<String, OwnedValue>,
    ) -> Option<PathBuf> {
        let hint = |key: &str| hints.get(key).and_then(|v| v.downcast_ref::<&str>().ok());
        [
            hint("image-path"),
            Some(app_icon),
            hint("desktop-entry"),
            Some(app),
        ]
        .into_iter()
        .flatten()
        .map(|name| name.strip_prefix("file://").unwrap_or(name))
        .filter(|name| !name.is_empty())
        .find_map(|name| {
            crate::launcher::find_icon(name, &self.theme)
                .or_else(|| crate::launcher::find_icon(&name.to_lowercase(), &self.theme))
        })
    }
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Server {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &mut self,
        app: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        _actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        expire_timeout: i32,
    ) -> u32 {
        let id = if replaces_id != 0 {
            replaces_id
        } else {
            self.last_id += 1;
            self.last_id
        };
        let critical = hints
            .get("urgency")
            .and_then(|v| v.downcast_ref::<u8>().ok())
            == Some(2);
        // 0 = never expire, -1 = server default.
        let timeout = match expire_timeout {
            0 => None,
            ms if ms > 0 => Some(Duration::from_millis(ms as u64)),
            _ if critical => None,
            _ => Some(Duration::from_secs(5)),
        };
        let icon = self.icon(&app, &app_icon, &hints);
        let note = Note {
            id,
            seq: 0,
            app,
            summary,
            body,
            timeout,
            icon,
        };
        let _ = self.tx.unbounded_send(Event::Notify(note));
        id
    }

    fn close_notification(&mut self, id: u32) {
        let _ = self.tx.unbounded_send(Event::Close(id));
    }

    fn get_capabilities(&self) -> Vec<String> {
        vec!["body".into()]
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        (
            "custom-shell".into(),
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
            "/org/freedesktop/Notifications",
            Server {
                tx,
                last_id: 0,
                theme,
            },
        )?
        .name("org.freedesktop.Notifications")?
        .build()
}
