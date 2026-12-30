//! Bar drawing: tags and window title, clock, system status.

use super::{State, mango, menu, tray};
use crate::ipc;
use gpui::{prelude::*, *};
use std::process::Command;

pub const HEIGHT: f32 = 40.;
const CHIP: f32 = 28.;
const APP_ICON: f32 = 18.;
const MAX_ICONS: usize = 4;

const BG: u32 = 0x171c1e;
const CHIP_BG: u32 = 0x1f2628;
const BORDER: u32 = 0x333e42;
const TEXT: u32 = 0xeaf1ed;
const SOFT: u32 = 0xa6b3b6;
const GREEN: u32 = 0xc4f494;
const ACTIVE_BG: u32 = 0x2a382d;
const ACTIVE_BORDER: u32 = 0x526b50;
const URGENT: u32 = 0xf2a27a;
const RED: u32 = 0xf28b82;

const FONT: &str = "JetBrains Mono";

/// SVG asset paths, served by `crate::assets`.
mod glyph {
    pub const CPU: &str = "icons/cpu-64-bit.svg";
    pub const RAM: &str = "icons/memory.svg";
    pub const TEMP: &str = "icons/thermometer.svg";
    pub const BATTERY: &str = "icons/battery.svg";
    pub const CHARGING: &str = "icons/battery-charging.svg";
    pub const WIFI: &str = "icons/wifi.svg";
    pub const WIFI_OFF: &str = "icons/wifi-off.svg";
    pub const ETHERNET: &str = "icons/ethernet.svg";
    pub const BLUETOOTH: &str = "icons/bluetooth.svg";
    pub const BLUETOOTH_OFF: &str = "icons/bluetooth-off.svg";
    pub const VOLUME: &str = "icons/volume-high.svg";
    pub const VOLUME_OFF: &str = "icons/volume-off.svg";
    pub const OVERVIEW: &str = "icons/view-grid.svg";
    pub const MIC: &str = "icons/microphone.svg";
    pub const MIC_OFF: &str = "icons/microphone-off.svg";
    pub const CAMERA: &str = "icons/video.svg";
    pub const SCREEN_SHARE: &str = "icons/monitor-share.svg";
}

/// Power saver -> balanced -> performance, then round again.
fn next_profile() -> zbus::Result<()> {
    const NAME: &str = "net.hadess.PowerProfiles";
    let bus = zbus::blocking::Connection::system()?;
    let proxy = zbus::blocking::Proxy::new(&bus, NAME, "/net/hadess/PowerProfiles", NAME)?;
    let next = match proxy.get_property::<String>("ActiveProfile")?.as_str() {
        "power-saver" => "balanced",
        "balanced" => "performance",
        _ => "power-saver",
    };
    // not every machine has a performance profile
    if proxy.set_property("ActiveProfile", next).is_err() {
        proxy.set_property("ActiveProfile", "power-saver")?;
    }
    Ok(())
}

pub struct Bar {
    output: String,
    display: DisplayId,
    state: Entity<State>,
}

impl Bar {
    pub fn new(
        output: String,
        display: DisplayId,
        state: Entity<State>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        Self {
            output,
            display,
            state,
        }
    }

    /// Left click activates the item (or opens its menu if it cannot be activated),
    /// middle click is the secondary action, right click opens the menu.
    fn tray_click(
        &mut self,
        item: tray::Item,
        button: MouseButton,
        x: Pixels,
        width: Pixels,
        cx: &mut Context<Self>,
    ) {
        // a click on the item whose menu is open only closes it
        if let Some((service, window)) = self.state.update(cx, |s, _| s.menu.take()) {
            let was_open = window
                .update(cx, |_, window, _| window.remove_window())
                .is_ok();
            if was_open && service == item.service {
                return;
            }
        }
        let (display, state) = (self.display, self.state.clone());
        cx.spawn(async move |_, cx| {
            let target = item.clone();
            let entries = cx
                .background_spawn(async move {
                    let method = match button {
                        MouseButton::Left if !target.only_menu => Some("Activate"),
                        MouseButton::Middle => Some("SecondaryActivate"),
                        MouseButton::Right if target.menu.is_none() => Some("ContextMenu"),
                        _ => None,
                    };
                    if let Some(method) = method {
                        match tray::activate(&target, method) {
                            Ok(()) => return None,
                            Err(e) if button != MouseButton::Left => {
                                eprintln!("tray {method}: {e}");
                                return None;
                            }
                            Err(_) => {} // no Activate: show the menu instead
                        }
                    }
                    tray::menu(&target.service, target.menu.as_deref()?)
                        .inspect_err(|e| eprintln!("tray menu: {e}"))
                        .ok()
                })
                .await;
            let (Some(entries), Some(path)) = (entries, item.menu) else {
                return;
            };
            let service = item.service.clone();
            let opening =
                cx.update(|cx| menu::open(display, (item.service, path), entries, x, width, cx));
            match opening.await {
                Ok(window) => {
                    cx.update(|cx| state.update(cx, |s, _| s.menu = Some((service, window.into()))))
                }
                Err(e) => eprintln!("cannot open tray menu: {e}"),
            }
        })
        .detach();
    }
}

fn chip() -> Div {
    div()
        .h(px(CHIP))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(9.))
        .bg(rgb(CHIP_BG))
        .border_1()
        .border_color(rgb(BORDER))
}

fn icon(glyph: &'static str, color: u32) -> Div {
    div()
        .flex_none()
        .child(svg().path(glyph).size(px(16.)).text_color(rgb(color)))
}

fn reading(glyph: &'static str, color: u32, value: String) -> Div {
    let text = if color == GREEN { GREEN } else { TEXT };
    chip().gap(px(6.)).child(icon(glyph, color)).child(
        div()
            .font_weight(FontWeight::BOLD)
            .text_color(rgb(text))
            .child(value),
    )
}

/// A tag number followed by one icon per program on it.
fn tag_chip(tag: &mango::Tag, clients: &[&mango::Client]) -> Div {
    // same program twice: one icon and a counter
    let mut apps: Vec<(&mango::Client, usize)> = Vec::new();
    for &c in clients {
        match apps.iter_mut().find(|(a, _)| a.appid == c.appid) {
            Some((_, n)) => *n += 1,
            None => apps.push((c, 1)),
        }
    }
    let number_color = if tag.urgent {
        URGENT
    } else if tag.active {
        GREEN
    } else {
        SOFT
    };
    let more = apps.len().saturating_sub(MAX_ICONS);

    chip()
        .cursor_pointer()
        .when(tag.active, |d| {
            d.bg(rgb(ACTIVE_BG)).border_color(rgb(ACTIVE_BORDER))
        })
        .when(tag.urgent, |d| d.border_color(rgb(URGENT)))
        .child(
            div()
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(number_color))
                .child(tag.index.to_string()),
        )
        .children(apps.into_iter().take(MAX_ICONS).map(|(app, n)| {
            div()
                .flex()
                .items_center()
                .gap(px(3.))
                .children(app.icon.clone().map(|p| img(p).size(px(APP_ICON))))
                .when(n > 1, |d| {
                    d.child(
                        div()
                            .text_size(px(10.))
                            .text_color(rgb(SOFT))
                            .child(format!("×{n}")),
                    )
                })
        }))
        .when(more > 0, |d| {
            d.child(
                div()
                    .text_size(px(10.))
                    .text_color(rgb(SOFT))
                    .child(format!("+{more}")),
            )
        })
}

fn wpctl(args: &'static [&'static str]) {
    // the audio watcher sees the change and shows the OSD
    std::thread::spawn(move || {
        Command::new("wpctl").args(args).status().ok();
        super::audio_changed();
    });
}

impl Render for Bar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = self.state.clone();
        let state = entity.read(cx);
        let s = &state.stats;
        let monitor = state.monitors.iter().find(|m| m.name == self.output);

        let overview = monitor.is_some_and(|m| m.overview);
        let tags = monitor.map(|m| m.tags.as_slice()).unwrap_or_default();
        let mut chips: Vec<Div> = tags
            .iter()
            .filter_map(|tag| {
                let clients: Vec<&mango::Client> = state
                    .clients
                    .iter()
                    .filter(|c| c.monitor == self.output && c.tags.contains(&tag.index))
                    .collect();
                // empty tags stay hidden unless you are on them
                if clients.is_empty() && !tag.active && !tag.urgent {
                    return None;
                }
                let (output, index) = (self.output.clone(), tag.index);
                Some(
                    tag_chip(tag, &clients).on_mouse_down(MouseButton::Left, move |_, _, _| {
                        mango::view_tag(&output, index)
                    }),
                )
            })
            .collect();
        // the overview replaces the tags with one label
        if overview {
            chips = vec![
                chip()
                    .gap(px(6.))
                    .child(icon(glyph::OVERVIEW, GREEN))
                    .child(div().font_weight(FontWeight::BOLD).child("Overview")),
            ];
        }

        let title = monitor.map(|m| m.title.clone()).unwrap_or_default();
        let left = div()
            .w(relative(0.42))
            .min_w_0()
            .overflow_hidden()
            .flex()
            .items_center()
            .gap(px(4.))
            .children(chips)
            .when(!title.is_empty(), |d| {
                d.child(
                    div()
                        .flex_none()
                        .w(px(1.))
                        .h(px(18.))
                        .mx(px(6.))
                        .bg(rgb(BORDER)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::BOLD)
                        .child(title),
                )
            });

        // shown only while something is capturing
        let p = state.privacy;
        let capturing: Vec<Div> = [
            (
                p.mic,
                if p.mic_muted {
                    glyph::MIC_OFF
                } else {
                    glyph::MIC
                },
                if p.mic_muted { SOFT } else { URGENT },
            ),
            (p.camera || s.camera, glyph::CAMERA, GREEN),
            (p.screen, glyph::SCREEN_SHARE, RED),
        ]
        .into_iter()
        .filter(|(on, _, _)| *on)
        .map(|(_, glyph, color)| icon(glyph, color))
        .collect();

        // laid over the whole bar, so it stays centred whatever the sides hold
        let clock = div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(
                chip()
                    .gap(px(10.))
                    .px(px(12.))
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(GREEN))
                            .child(s.time.clone()),
                    )
                    .child(div().w(px(1.)).h(px(14.)).bg(rgb(BORDER)))
                    .child(s.date.clone())
                    .when(!capturing.is_empty(), |d| {
                        d.child(div().w(px(1.)).h(px(14.)).bg(rgb(BORDER)))
                            .children(capturing)
                    }),
            );

        let temp = s.temp.map(|t| {
            reading(
                glyph::TEMP,
                if t >= 80 { URGENT } else { SOFT },
                format!("{t}°"),
            )
        });
        let battery = s.battery.map(|(percent, plugged)| {
            let color = if percent <= 20 && !plugged {
                URGENT
            } else {
                GREEN
            };
            reading(
                if plugged {
                    glyph::CHARGING
                } else {
                    glyph::BATTERY
                },
                color,
                format!("{percent}%"),
            )
            .cursor_pointer()
            .on_mouse_down(MouseButton::Right, |_, _, _| {
                // the OSD watcher sees the change and shows it
                std::thread::spawn(|| {
                    if let Err(e) = next_profile() {
                        eprintln!("power profile: {e}");
                    }
                });
            })
        });

        let net = if s.wifi {
            icon(glyph::WIFI, GREEN)
        } else if s.ethernet {
            icon(glyph::ETHERNET, GREEN)
        } else {
            icon(glyph::WIFI_OFF, SOFT)
        };
        let bluetooth = if s.bluetooth {
            glyph::BLUETOOTH
        } else {
            glyph::BLUETOOTH_OFF
        };
        let volume = if state.muted {
            glyph::VOLUME_OFF
        } else {
            glyph::VOLUME
        };
        let line = window.line_height();

        let toggles = chip()
            .gap(px(14.))
            .px(px(11.))
            .child(
                net.cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, _| ipc::send("net")),
            )
            .child(
                icon(bluetooth, if s.bluetooth_connected { GREEN } else { SOFT })
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, _| ipc::send("bt")),
            )
            .child(
                icon(volume, SOFT)
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, _| {
                        wpctl(&["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"])
                    })
                    .on_scroll(move |ev, _, _| {
                        let y = ev.delta.pixel_delta(line).y;
                        if y == px(0.) {
                            return; // a touchpad ends each swipe with an empty event
                        }
                        wpctl(if y > px(0.) {
                            &["set-volume", "-l", "1.0", "@DEFAULT_AUDIO_SINK@", "5%+"]
                        } else {
                            &["set-volume", "@DEFAULT_AUDIO_SINK@", "5%-"]
                        })
                    }),
            );

        let buttons = state.tray.iter().enumerate().map(|(i, item)| {
            let picture = match &item.icon {
                tray::Icon::File(path) => img(path.clone()),
                tray::Icon::Pixels(image) => img(image.clone()),
            };
            let item = item.clone();
            div()
                .id(("tray", i))
                .flex_none()
                .cursor_pointer()
                .child(picture.size(px(APP_ICON)))
                .on_any_mouse_down(cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    this.tray_click(
                        item.clone(),
                        e.button,
                        e.position.x,
                        window.viewport_size().width,
                        cx,
                    )
                }))
        });
        let buttons: Vec<_> = buttons.collect();
        let tray = (!buttons.is_empty()).then(|| chip().gap(px(12.)).children(buttons));

        let right = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .children(tray)
            .child(div().w(px(4.)))
            .child(reading(glyph::CPU, SOFT, format!("{}%", s.cpu)))
            .child(reading(glyph::RAM, SOFT, format!("{}%", s.ram)))
            .children(temp)
            .children(battery)
            .child(div().w(px(4.)))
            .child(toggles);

        div()
            .relative()
            .size_full()
            .flex()
            .items_center()
            .justify_between()
            .px(px(8.))
            .bg(rgb(BG))
            .border_b_1()
            .border_color(rgb(BORDER))
            .font_family(FONT)
            .text_size(px(12.))
            .text_color(rgb(TEXT))
            .child(clock)
            .child(left)
            .child(right)
    }
}
