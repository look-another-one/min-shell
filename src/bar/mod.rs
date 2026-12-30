//! Top bar: one layer surface per monitor, fed by MangoWM IPC and a few system readings.

mod icons;
mod mango;
mod menu;
mod privacy;
mod stats;
mod tray;
mod view;

pub use stats::audio_changed;

use futures::{StreamExt, channel::mpsc};
use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
use gpui::{prelude::*, *};
use std::{collections::HashMap, env};
use uuid::Uuid;

pub enum Msg {
    Monitors(Vec<mango::Monitor>),
    Clients(Vec<mango::Client>),
    Stats(stats::Stats),
    Muted(bool),
    Tray(Vec<tray::Item>),
    Privacy(privacy::Privacy),
}

/// Latest readings, shared by every bar.
#[derive(Default)]
pub struct State {
    pub monitors: Vec<mango::Monitor>,
    pub clients: Vec<mango::Client>,
    pub stats: stats::Stats,
    pub muted: bool,
    pub tray: Vec<tray::Item>,
    pub privacy: privacy::Privacy,
    /// The open tray menu and the item it belongs to.
    pub menu: Option<(String, AnyWindowHandle)>,
}

pub fn start(cx: &mut App) {
    let Some(socket) = env::var_os("MANGO_INSTANCE_SIGNATURE") else {
        return eprintln!("bar disabled: MANGO_INSTANCE_SIGNATURE is not set");
    };
    let (tx, mut rx) = mpsc::unbounded();
    mango::spawn(socket.into(), tx.clone());
    stats::spawn(tx.clone());
    privacy::spawn(tx.clone());
    tray::spawn(tx);

    let state = cx.new(|_| State::default());
    cx.spawn(async move |cx| {
        let mut bars: HashMap<String, (DisplayId, WindowHandle<view::Bar>)> = HashMap::new();
        while let Some(msg) = rx.next().await {
            cx.update(|cx| {
                state.update(cx, |s, cx| {
                    let changed = match msg {
                        Msg::Monitors(m) => replace(&mut s.monitors, m),
                        Msg::Clients(c) => replace(&mut s.clients, c),
                        Msg::Stats(v) => replace(&mut s.stats, v),
                        Msg::Muted(m) => replace(&mut s.muted, m),
                        Msg::Privacy(p) => replace(&mut s.privacy, p),
                        Msg::Tray(items) => {
                            // free the textures of icons that are gone
                            for old in &s.tray {
                                if let tray::Icon::Pixels(image) = &old.icon
                                    && !items.iter().any(|i| i.icon == old.icon)
                                {
                                    cx.drop_image(image.clone(), None);
                                }
                            }
                            replace(&mut s.tray, items)
                        }
                    };
                    if changed {
                        cx.notify();
                    }
                })
            });

            // Open a bar for every monitor that lacks one, drop bars of unplugged ones.
            // Stats arrive every second, so a display GPUI learns about late is retried.
            let (names, displays) = cx.update(|cx| {
                let names: Vec<String> = state
                    .read(cx)
                    .monitors
                    .iter()
                    .map(|m| m.name.clone())
                    .collect();
                let displays: Vec<(Uuid, DisplayId)> = cx
                    .displays()
                    .iter()
                    .filter_map(|d| Some((d.uuid().ok()?, d.id())))
                    .collect();
                (names, displays)
            });
            // GPUI identifies an output by a UUID derived from its name ("eDP-1")
            let find = |name: &str| {
                let uuid = Uuid::new_v5(&Uuid::NAMESPACE_DNS, name.as_bytes());
                displays.iter().find(|d| d.0 == uuid).map(|d| d.1)
            };

            bars.retain(|name, (id, window)| {
                let keep = names.contains(name) && find(name) == Some(*id);
                if !keep {
                    let _ = cx.update(|cx| window.update(cx, |_, win, _| win.remove_window()));
                }
                keep
            });
            for name in names {
                let Some(id) = find(&name) else { continue };
                if bars.contains_key(&name) {
                    continue;
                }
                let (state, output) = (state.clone(), name.clone());
                let opened = cx
                    .open_window(options(id), move |_, cx| {
                        cx.new(|cx| view::Bar::new(output, id, state, cx))
                    })
                    .await;
                match opened {
                    Ok(window) => {
                        bars.insert(name, (id, window));
                    }
                    Err(e) => eprintln!("cannot open bar on {name}: {e}"),
                }
            }
        }
    })
    .detach();
}

fn replace<T: PartialEq>(old: &mut T, new: T) -> bool {
    let changed = *old != new;
    *old = new;
    changed
}

fn options(display: DisplayId) -> WindowOptions {
    WindowOptions {
        titlebar: None,
        focus: false,
        display_id: Some(display),
        // width 0 with LEFT | RIGHT: the compositor stretches it across the output
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(0.), px(view::HEIGHT)),
        })),
        window_background: WindowBackgroundAppearance::Opaque,
        kind: WindowKind::LayerShell(LayerShellOptions {
            namespace: "bar".into(),
            layer: Layer::Top,
            anchor: Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
            exclusive_zone: Some(px(view::HEIGHT)),
            keyboard_interactivity: KeyboardInteractivity::None,
            ..Default::default()
        }),
        ..Default::default()
    }
}
