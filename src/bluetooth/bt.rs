//! Bluetooth backend: BlueZ (`bluetoothd`) over the system D-Bus.
use std::{
    cmp::Reverse,
    collections::HashMap,
    sync::{Mutex, OnceLock},
};

use futures::channel::{mpsc, oneshot};
use zbus::{
    blocking::{Connection, Proxy},
    zvariant::{ObjectPath, OwnedObjectPath, OwnedValue},
};

pub type Res<T> = Result<T, String>;

const BLUEZ: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const BATTERY: &str = "org.bluez.Battery1";
const AGENT_PATH: &str = "/org/min_shell/agent";

type Props = HashMap<String, OwnedValue>;

fn err(e: impl std::fmt::Display) -> String {
    let e = e.to_string();
    if e.contains("ServiceUnknown") || e.contains("NameHasNoOwner") {
        "bluetoothd is not running (hardware.bluetooth.enable = true)".into()
    } else {
        e.replace("org.bluez.Error.", "")
    }
}

/// One connection for the whole daemon: BlueZ ends a client's discovery when it disconnects.
fn conn() -> Res<&'static Connection> {
    static CONN: OnceLock<Connection> = OnceLock::new();
    if let Some(c) = CONN.get() {
        return Ok(c);
    }
    let c = Connection::system().map_err(err)?;
    Ok(CONN.get_or_init(|| c))
}

fn proxy<'a>(path: &'a str, interface: &'static str) -> Res<Proxy<'a>> {
    Proxy::new(conn()?, BLUEZ, path, interface).map_err(err)
}

fn call(path: &str, interface: &'static str, method: &str) -> Res<()> {
    proxy(path, interface)?
        .call_method(method, &())
        .map(drop)
        .map_err(err)
}

fn string(p: &Props, key: &str) -> String {
    p.get(key)
        .and_then(|v| v.downcast_ref::<&str>().ok())
        .unwrap_or_default()
        .to_string()
}

fn flag(p: &Props, key: &str) -> bool {
    p.get(key)
        .and_then(|v| v.downcast_ref::<bool>().ok())
        .unwrap_or(false)
}

#[derive(Clone, Debug)]
pub struct Adapter {
    pub path: String,
    pub powered: bool,
    pub scanning: bool,
}

#[derive(Clone, Debug)]
pub struct Device {
    pub path: String,
    pub addr: String,
    pub name: String,
    pub icon: String,
    pub paired: bool,
    pub connected: bool,
    pub trusted: bool,
    pub rssi: Option<i16>,
    pub battery: Option<u8>,
}

impl Device {
    /// BlueZ falls back to the address ("AA-BB-...") when a device sends no name.
    pub fn named(&self) -> bool {
        !self.name.is_empty() && self.name != self.addr.replace(':', "-")
    }
    pub fn kind(&self) -> &'static str {
        match self.icon.as_str() {
            "audio-headset" | "audio-headphones" => "Headphones",
            "audio-card" => "Speaker",
            "input-keyboard" => "Keyboard",
            "input-mouse" => "Mouse",
            "input-gaming" => "Controller",
            "input-tablet" => "Tablet",
            "phone" => "Phone",
            "computer" => "Computer",
            _ => "Device",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub adapter: Option<Adapter>,
    pub devices: Vec<Device>,
}

pub fn snapshot() -> Res<Snapshot> {
    let reply = conn()?
        .call_method(
            Some(BLUEZ),
            "/",
            Some("org.freedesktop.DBus.ObjectManager"),
            "GetManagedObjects",
            &(),
        )
        .map_err(err)?;
    let objects: HashMap<OwnedObjectPath, HashMap<String, Props>> =
        reply.body().deserialize().map_err(err)?;

    let mut adapters: Vec<(&OwnedObjectPath, &Props)> = objects
        .iter()
        .filter_map(|(path, interfaces)| Some((path, interfaces.get(ADAPTER)?)))
        .collect();
    adapters.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
    let Some((path, props)) = adapters.first() else {
        return Ok(Snapshot::default());
    };
    let adapter = Adapter {
        path: path.as_str().to_string(),
        powered: flag(props, "Powered"),
        scanning: flag(props, "Discovering"),
    };

    let prefix = format!("{}/", adapter.path);
    let mut devices: Vec<Device> = objects
        .iter()
        .filter_map(|(path, interfaces)| {
            let d = interfaces.get(DEVICE)?;
            path.as_str().starts_with(&prefix).then(|| Device {
                path: path.as_str().to_string(),
                addr: string(d, "Address"),
                name: string(d, "Alias"),
                icon: string(d, "Icon"),
                paired: flag(d, "Paired"),
                connected: flag(d, "Connected"),
                trusted: flag(d, "Trusted"),
                rssi: d.get("RSSI").and_then(|v| v.downcast_ref::<i16>().ok()),
                battery: interfaces
                    .get(BATTERY)
                    .and_then(|b| b.get("Percentage"))
                    .and_then(|v| v.downcast_ref::<u8>().ok()),
            })
        })
        // scans pick up a lot of nameless BLE advertisers
        .filter(|d| d.paired || d.connected || d.named())
        .collect();
    devices.sort_by_key(|d| {
        (
            !d.connected,
            !d.paired,
            !d.named(),
            Reverse(d.rssi),
            d.name.to_lowercase(),
        )
    });
    Ok(Snapshot {
        adapter: Some(adapter),
        devices,
    })
}

pub fn set_power(adapter: &str, on: bool) -> Res<()> {
    proxy(adapter, ADAPTER)?
        .set_property("Powered", on)
        .map_err(err)?;
    if on {
        scan(adapter, true);
    }
    Ok(())
}

/// Starting twice or stopping what never started is harmless, so errors are ignored.
pub fn scan(adapter: &str, on: bool) {
    let method = if on {
        "StartDiscovery"
    } else {
        "StopDiscovery"
    };
    let _ = call(adapter, ADAPTER, method);
}

pub fn connect(device: &str) -> Res<()> {
    call(device, DEVICE, "Connect")
}

pub fn disconnect(device: &str) -> Res<()> {
    call(device, DEVICE, "Disconnect")
}

pub fn set_trusted(device: &str, on: bool) -> Res<()> {
    proxy(device, DEVICE)?
        .set_property("Trusted", on)
        .map_err(err)
}

pub fn forget(adapter: &str, device: &str) -> Res<()> {
    let device = ObjectPath::try_from(device).map_err(err)?;
    proxy(adapter, ADAPTER)?
        .call_method("RemoveDevice", &(device,))
        .map(drop)
        .map_err(err)
}

// ---------- pairing ----------

/// A question the pairing agent asks the user.
pub struct Prompt {
    /// D-Bus path of the device
    pub device: String,
    /// the code to compare, if BlueZ sent one
    pub passkey: Option<u32>,
    pub reply: oneshot::Sender<bool>,
}

static PROMPTS: Mutex<Option<mpsc::UnboundedSender<Prompt>>> = Mutex::new(None);

/// Prompts go to the newest window; with no window they are rejected.
pub fn prompts() -> mpsc::UnboundedReceiver<Prompt> {
    let (tx, rx) = mpsc::unbounded();
    *PROMPTS.lock().unwrap() = Some(tx);
    rx
}

async fn ask(device: &str, passkey: Option<u32>) -> zbus::fdo::Result<()> {
    let (reply, answer) = oneshot::channel();
    let prompt = Prompt {
        device: device.to_string(),
        passkey,
        reply,
    };
    let sent = PROMPTS
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|tx| tx.unbounded_send(prompt).is_ok());
    if sent && matches!(answer.await, Ok(true)) {
        Ok(())
    } else {
        Err(zbus::fdo::Error::Failed("rejected".into()))
    }
}

/// Only confirmations are supported. Typed PINs and passkeys are not implemented, so BlueZ
/// fails those pairings ("unknown method"); use `bluetoothctl` for such devices.
struct Agent;

#[zbus::interface(name = "org.bluez.Agent1")]
impl Agent {
    fn release(&self) {}

    fn cancel(&self) {}

    async fn request_confirmation(
        &self,
        device: ObjectPath<'_>,
        passkey: u32,
    ) -> zbus::fdo::Result<()> {
        ask(device.as_str(), Some(passkey)).await
    }

    async fn request_authorization(&self, device: ObjectPath<'_>) -> zbus::fdo::Result<()> {
        ask(device.as_str(), None).await
    }

    fn display_passkey(&self, _device: ObjectPath<'_>, _passkey: u32, _entered: u16) {}

    fn display_pin_code(&self, _device: ObjectPath<'_>, _pincode: &str) {}
}

/// Pair, then trust and connect: some headsets refuse to reconnect later if they stay untrusted.
/// The agent is only registered while pairing, so it never answers requests with no window open.
pub fn pair(device: &str) -> Res<()> {
    conn()?.object_server().at(AGENT_PATH, Agent).map_err(err)?;
    let agent = ObjectPath::try_from(AGENT_PATH).map_err(err)?;
    let manager = proxy("/org/bluez", "org.bluez.AgentManager1")?;
    // "already registered" after an earlier failure is fine
    let _ = manager.call_method("RegisterAgent", &(&agent, "DisplayYesNo"));
    // no early return between register and unregister
    let paired = manager
        .call_method("RequestDefaultAgent", &(&agent,))
        .map_err(err)
        .and_then(|_| call(device, DEVICE, "Pair"));
    let _ = manager.call_method("UnregisterAgent", &(&agent,));
    paired?;

    set_trusted(device, true)?;
    connect(device).map_err(|e| format!("Paired, but could not connect: {e}").into())
}
