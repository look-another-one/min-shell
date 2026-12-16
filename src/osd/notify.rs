use super::{Event, Note, Tx};
use std::{collections::HashMap, time::Duration};
use zbus::zvariant::OwnedValue;

struct Server {
    tx: Tx,
    last_id: u32,
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Server {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &mut self,
        app: String,
        replaces_id: u32,
        _icon: String,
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
        let critical = hints.get("urgency").and_then(|v| v.downcast_ref::<u8>().ok()) == Some(2);
        // 0 = never expire, -1 = server default.
        let timeout = match expire_timeout {
            0 => None,
            ms if ms > 0 => Some(Duration::from_millis(ms as u64)),
            _ if critical => None,
            _ => Some(Duration::from_secs(5)),
        };
        let note = Note { id, seq: 0, app, summary, body, timeout };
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
        ("custom-shell".into(), "humen".into(), "0.1.0".into(), "1.2".into())
    }
}

pub fn serve(tx: Tx) -> zbus::Result<zbus::blocking::Connection> {
    zbus::blocking::connection::Builder::session()?
        .serve_at("/org/freedesktop/Notifications", Server { tx, last_id: 0 })?
        .name("org.freedesktop.Notifications")?
        .build()
}
