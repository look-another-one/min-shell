//! System tray: we act as the StatusNotifierWatcher, and poll the registered items.

use super::Msg;
use crate::{launcher::find_icon, supervise};
use futures::channel::mpsc::UnboundedSender;
use gpui::RenderImage;
use std::{
    collections::HashMap,
    error::Error,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
    time::Duration,
};
use zbus::{
    blocking::Connection,
    zvariant::{Array, Dict, ObjectPath, OwnedValue, Structure, Value},
};

const ITEM: &str = "org.kde.StatusNotifierItem";
const DBUSMENU: &str = "com.canonical.dbusmenu";

#[derive(Clone, PartialEq)]
pub enum Icon {
    File(PathBuf),
    Pixels(Arc<RenderImage>),
}

#[derive(Clone, PartialEq)]
pub struct Item {
    /// Bus name and object path of the item.
    pub service: String,
    pub path: String,
    pub icon: Icon,
    /// Object path of its menu, if it has one.
    pub menu: Option<String>,
    /// The item only has a menu, nothing to activate.
    pub only_menu: bool,
}

/// One line of an item's menu.
pub struct Entry {
    pub id: i32,
    pub label: String,
    pub depth: u8,
    pub enabled: bool,
    pub separator: bool,
    pub checked: bool,
    pub submenu: bool,
}

type Registry = Arc<Mutex<Vec<(String, String)>>>;

/// A panic elsewhere must not leave the tray locked forever.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Watcher {
    items: Registry,
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(
        &mut self,
        service: &str,
        #[zbus(header)] header: zbus::message::Header<'_>,
    ) {
        // apps send either their bus name, or only an object path on the calling connection
        let item = if service.starts_with('/') {
            let Some(sender) = header.sender() else {
                return;
            };
            (sender.to_string(), service.to_string())
        } else {
            (service.to_string(), "/StatusNotifierItem".to_string())
        };
        let mut items = lock(&self.items);
        if !items.contains(&item) {
            items.push(item);
        }
    }

    fn register_status_notifier_host(&self, _service: &str) {}

    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        lock(&self.items)
            .iter()
            .map(|(s, p)| format!("{s}{p}"))
            .collect()
    }

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }
}

fn string<'a>(props: &'a HashMap<String, OwnedValue>, key: &str) -> &'a str {
    props
        .get(key)
        .and_then(|v| v.downcast_ref::<&str>().ok())
        .unwrap_or_default()
}

/// The largest of the raw images an item sends: (width, height, ARGB bytes).
fn pixmap(value: Option<&OwnedValue>) -> Option<(u32, u32, Vec<u8>)> {
    let list = value?.downcast_ref::<&Array>().ok()?;
    list.iter()
        .filter_map(|v| {
            let fields = v.downcast_ref::<&Structure>().ok()?.fields();
            let width = fields.first()?.downcast_ref::<i32>().ok()?;
            let height = fields.get(1)?.downcast_ref::<i32>().ok()?;
            let bytes: Vec<u8> = fields
                .get(2)?
                .downcast_ref::<&Array>()
                .ok()?
                .iter()
                .filter_map(|b| b.downcast_ref::<u8>().ok())
                .collect();
            Some((
                u32::try_from(width).ok()?,
                u32::try_from(height).ok()?,
                bytes,
            ))
        })
        .max_by_key(|p| p.0)
}

fn render(width: u32, height: u32, mut bytes: Vec<u8>) -> Option<Icon> {
    // network order ARGB to the BGRA that GPUI draws
    bytes
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .for_each(|p| p.reverse());
    let buffer = image::RgbaImage::from_raw(width, height, bytes)?;
    Some(Icon::Pixels(Arc::new(RenderImage::new(vec![
        image::Frame::new(buffer),
    ]))))
}

/// Looks for `name` inside the item's private icon directory.
fn in_dir(dir: &Path, name: &str, depth: u8) -> Option<PathBuf> {
    let mut subdirs = Vec::new();
    for path in std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()) {
        if path.is_dir() {
            subdirs.push(path);
        } else if path.file_stem().is_some_and(|s| s == name)
            && path.extension().is_some_and(|e| e == "png" || e == "svg")
        {
            return Some(path);
        }
    }
    if depth == 0 {
        return None;
    }
    subdirs.iter().find_map(|d| in_dir(d, name, depth - 1))
}

#[derive(PartialEq)]
struct Source {
    name: String,
    dir: String,
    pixels: Option<(u32, u32, Vec<u8>)>,
}

impl Source {
    fn read(props: &HashMap<String, OwnedValue>) -> Self {
        let attention = string(props, "Status") == "NeedsAttention";
        let (name, pixels) = if attention && !string(props, "AttentionIconName").is_empty() {
            ("AttentionIconName", "AttentionIconPixmap")
        } else {
            ("IconName", "IconPixmap")
        };
        let name = string(props, name).to_string();
        Self {
            dir: string(props, "IconThemePath").to_string(),
            // a named icon wins, so skip decoding the raw one
            pixels: if name.is_empty() {
                pixmap(props.get(pixels))
            } else {
                None
            },
            name,
        }
    }

    fn icon(&self, theme: &str) -> Option<Icon> {
        if let Some((w, h, bytes)) = &self.pixels {
            return render(*w, *h, bytes.clone());
        }
        let private = (!self.dir.is_empty())
            .then(|| in_dir(Path::new(&self.dir), &self.name, 4))
            .flatten();
        private
            .or_else(|| find_icon(&self.name, theme))
            .or_else(|| find_icon("application-x-executable", theme))
            .map(Icon::File)
    }
}

fn properties(
    conn: &Connection,
    service: &str,
    path: &str,
) -> zbus::Result<HashMap<String, OwnedValue>> {
    let reply = conn.call_method(
        Some(service),
        path,
        Some("org.freedesktop.DBus.Properties"),
        "GetAll",
        &(ITEM,),
    )?;
    let body = reply.body();
    body.deserialize()
}

fn alive(conn: &Connection, service: &str) -> bool {
    conn.call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus"),
        "NameHasOwner",
        &(service,),
    )
    .and_then(|r| r.body().deserialize::<bool>())
    .unwrap_or(false)
}

fn serve(tx: &UnboundedSender<Msg>) -> Result<(), Box<dyn Error>> {
    let items = Registry::default();
    let conn = zbus::blocking::connection::Builder::session()?
        .serve_at(
            "/StatusNotifierWatcher",
            Watcher {
                items: items.clone(),
            },
        )?
        // fails while another bar holds the tray; supervise retries
        .name("org.kde.StatusNotifierWatcher")?
        .build()?;
    let theme = freedesktop_icons::default_theme_gtk().unwrap_or_else(|| "hicolor".into());
    // an icon is only rebuilt when its source changes, so textures are reused
    let mut cache: HashMap<(String, String), (Source, Option<Icon>)> = HashMap::new();
    let mut sent = Vec::new();

    loop {
        let registered = lock(&items).clone();
        let mut list = Vec::new();
        for key in &registered {
            let (service, path) = key;
            let Ok(props) = properties(&conn, service, path) else {
                if !alive(&conn, service) {
                    lock(&items).retain(|i| i != key);
                    cache.remove(key);
                }
                continue;
            };
            if string(&props, "Status") == "Passive" {
                continue;
            }
            let source = Source::read(&props);
            if cache.get(key).is_none_or(|(old, _)| *old != source) {
                let icon = source.icon(&theme);
                cache.insert(key.clone(), (source, icon));
            }
            let Some(icon) = cache[key].1.clone() else {
                continue;
            };
            let menu = props
                .get("Menu")
                .and_then(|v| v.downcast_ref::<&ObjectPath>().ok())
                .map(|p| p.to_string())
                .filter(|p| p != "/NO_DBUSMENU");
            list.push(Item {
                service: service.clone(),
                path: path.clone(),
                icon,
                menu,
                only_menu: props
                    .get("ItemIsMenu")
                    .and_then(|v| v.downcast_ref::<bool>().ok())
                    == Some(true),
            });
        }
        if list != sent {
            sent = list.clone();
            tx.unbounded_send(Msg::Tray(list))?;
        }
        thread::sleep(Duration::from_millis(500));
    }
}

pub fn spawn(tx: UnboundedSender<Msg>) {
    supervise::spawn("tray", move || serve(&tx));
}

/// `method` is Activate, SecondaryActivate or ContextMenu. Blocks.
pub fn activate(item: &Item, method: &str) -> zbus::Result<()> {
    Connection::session()?
        .call_method(
            Some(item.service.as_str()),
            item.path.as_str(),
            Some(ITEM),
            method,
            &(0i32, 0i32),
        )
        .map(drop)
}

fn property<'a, 'v>(props: &'a Dict<'_, 'v>, key: &str) -> Option<&'a Value<'v>> {
    props
        .iter()
        .find(|(k, _)| k.downcast_ref::<&str>().is_ok_and(|k| k == key))
        .map(|(_, v)| v)
}

fn text<'a>(props: &'a Dict<'_, '_>, key: &str) -> &'a str {
    property(props, key)
        .and_then(|v| v.downcast_ref::<&str>().ok())
        .unwrap_or_default()
}

fn flag(props: &Dict<'_, '_>, key: &str) -> Option<bool> {
    property(props, key).and_then(|v| v.downcast_ref::<bool>().ok())
}

/// Adds one `(id, properties, children)` node and everything under it.
fn walk(node: &Value<'_>, depth: u8, out: &mut Vec<Entry>) {
    let Ok(node) = node.downcast_ref::<&Structure>() else {
        return;
    };
    let [id, props, children] = node.fields() else {
        return;
    };
    let (Ok(id), Ok(props)) = (id.downcast_ref::<i32>(), props.downcast_ref::<&Dict>()) else {
        return;
    };
    if flag(props, "visible") == Some(false) {
        return;
    }
    let submenu = text(props, "children-display") == "submenu";
    out.push(Entry {
        id,
        // "_" marks a keyboard mnemonic, "__" is a real underscore
        label: text(props, "label")
            .replace("__", "\0")
            .replace('_', "")
            .replace('\0', "_"),
        depth,
        enabled: flag(props, "enabled") != Some(false),
        separator: text(props, "type") == "separator",
        checked: property(props, "toggle-state").and_then(|v| v.downcast_ref::<i32>().ok())
            == Some(1),
        submenu,
    });
    if submenu && let Ok(children) = children.downcast_ref::<&Array>() {
        for child in children.iter() {
            walk(child, depth + 1, out);
        }
    }
}

/// The whole menu, submenus listed under their parent. Blocks.
pub fn menu(service: &str, path: &str) -> zbus::Result<Vec<Entry>> {
    let conn = Connection::session()?;
    // some apps only fill the menu after this; not all of them implement it
    let _ = conn.call_method(Some(service), path, Some(DBUSMENU), "AboutToShow", &(0i32,));
    let reply = conn.call_method(
        Some(service),
        path,
        Some(DBUSMENU),
        "GetLayout",
        &(0i32, -1i32, Vec::<&str>::new()),
    )?;
    let body = reply.body();
    // (revision, root node); the root itself is not a menu line
    type MenuNode = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);
    let (_, (_, _, children)): (u32, MenuNode) = body.deserialize()?;
    let mut entries = Vec::new();
    for child in &children {
        walk(child, 0, &mut entries);
    }
    Ok(entries)
}

/// Tells the app a menu line was chosen. Blocks.
pub fn click(service: &str, path: &str, id: i32) -> zbus::Result<()> {
    Connection::session()?
        .call_method(
            Some(service),
            path,
            Some(DBUSMENU),
            "Event",
            &(id, "clicked", Value::from(0i32), 0u32),
        )
        .map(drop)
}
