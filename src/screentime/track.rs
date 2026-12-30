//! Every few seconds, credits the focused window's app unless the seat is idle.
//! Time is counted in ticks, so a suspended machine adds nothing.

use crate::supervise;
use serde_json::Value;
use std::{
    env,
    error::Error,
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    thread,
    time::Duration,
};
use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_registry, wl_seat},
};
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1::{self as notification, ExtIdleNotificationV1},
    ext_idle_notifier_v1::ExtIdleNotifierV1,
};

const TICK: u64 = 5;
/// No input for this long counts as away. Idle inhibitors (video) keep counting.
const IDLE_MS: u32 = 120_000;

static IDLE: AtomicBool = AtomicBool::new(false);

pub fn start() {
    let Some(socket) = env::var_os("MANGO_INSTANCE_SIGNATURE") else {
        return eprintln!("screentime disabled: MANGO_INSTANCE_SIGNATURE is not set");
    };
    supervise::spawn("screentime idle", watch_idle);
    supervise::spawn("screentime", move || {
        let db = super::open_db()?;
        loop {
            thread::sleep(Duration::from_secs(TICK));
            if IDLE.load(Relaxed) {
                continue;
            }
            let mut stream = UnixStream::connect(&socket)?;
            stream.set_read_timeout(Some(Duration::from_secs(2)))?;
            writeln!(stream, "get focusing-client")?;
            let mut line = String::new();
            BufReader::new(stream).read_line(&mut line)?;
            // no focused window: the reply has no appid
            let reply: Value = serde_json::from_str(&line)?;
            if let Some(app) = reply["appid"].as_str().filter(|a| !a.is_empty()) {
                db.execute(
                    "INSERT INTO usage(day, app, secs) VALUES(date('now','localtime'), ?1, ?2)
                     ON CONFLICT(day, app) DO UPDATE SET secs = secs + ?2",
                    (app, TICK as i64),
                )?;
            }
        }
    });
}

struct Idle;

fn watch_idle() -> Result<(), Box<dyn Error>> {
    IDLE.store(false, Relaxed);
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<Idle>(&conn)?;
    let qh = queue.handle();
    let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=1, ())?;
    let notifier: ExtIdleNotifierV1 = globals.bind(&qh, 1..=1, ())?;
    notifier.get_idle_notification(IDLE_MS, &seat, &qh, ());
    loop {
        queue.blocking_dispatch(&mut Idle)?;
    }
}

impl Dispatch<ExtIdleNotificationV1, ()> for Idle {
    fn event(
        _: &mut Self,
        _: &ExtIdleNotificationV1,
        event: notification::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            notification::Event::Idled => IDLE.store(true, Relaxed),
            notification::Event::Resumed => IDLE.store(false, Relaxed),
            _ => {}
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Idle {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Idle: ignore wl_seat::WlSeat);
delegate_noop!(Idle: ExtIdleNotifierV1);
