//! Bar drawing: tags and window title, clock, system status.

use super::{State, mango};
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

const FONT: &str = "JetBrains Mono";
const NERD: &str = "JetBrainsMono Nerd Font";

/// Nerd Font glyphs (Material Design range).
mod glyph {
    pub const CLIPBOARD: &str = "\u{f0a38}";
    pub const BELL: &str = "\u{f009c}";
    pub const CPU: &str = "\u{f061a}";
    pub const RAM: &str = "\u{f035b}";
    pub const TEMP: &str = "\u{f050f}";
    pub const BATTERY: &str = "\u{f0079}";
    pub const CHARGING: &str = "\u{f0084}";
    pub const WIFI: &str = "\u{f05a9}";
    pub const WIFI_OFF: &str = "\u{f05aa}";
    pub const ETHERNET: &str = "\u{f0200}";
    pub const BLUETOOTH: &str = "\u{f00af}";
    pub const BLUETOOTH_OFF: &str = "\u{f00b2}";
    pub const VOLUME: &str = "\u{f057e}";
    pub const VOLUME_OFF: &str = "\u{f0581}";
}

pub struct Bar {
    output: String,
    state: Entity<State>,
}

impl Bar {
    pub fn new(output: String, state: Entity<State>, cx: &mut Context<Self>) -> Self {
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        Self { output, state }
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
        .font_family(NERD)
        .text_size(px(15.))
        .text_color(rgb(color))
        .child(glyph)
}

fn reading(glyph: &'static str, color: u32, value: String) -> Div {
    let text = if color == GREEN { GREEN } else { TEXT };
    chip()
        .gap(px(6.))
        .child(icon(glyph, color))
        .child(div().font_weight(FontWeight::BOLD).text_color(rgb(text)).child(value))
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
        .when(tag.active, |d| d.bg(rgb(ACTIVE_BG)).border_color(rgb(ACTIVE_BORDER)))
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
                    d.child(div().text_size(px(10.)).text_color(rgb(SOFT)).child(format!("×{n}")))
                })
        }))
        .when(more > 0, |d| {
            d.child(div().text_size(px(10.)).text_color(rgb(SOFT)).child(format!("+{more}")))
        })
}

fn wpctl(args: &'static [&'static str]) {
    // the audio watcher sees the change and shows the OSD
    std::thread::spawn(move || Command::new("wpctl").args(args).status());
}

impl Render for Bar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let s = &state.stats;
        let monitor = state.monitors.iter().find(|m| m.name == self.output);

        let tags = monitor.map(|m| m.tags.as_slice()).unwrap_or_default();
        let chips: Vec<Div> = tags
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
                Some(tag_chip(tag, &clients).on_mouse_down(MouseButton::Left, move |_, _, _| {
                    mango::view_tag(&output, index)
                }))
            })
            .collect();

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
                d.child(div().flex_none().w(px(1.)).h(px(18.)).mx(px(6.)).bg(rgb(BORDER)))
                    .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::BOLD).child(title))
            });

        // laid over the whole bar, so it stays centred whatever the sides hold
        let clock = div().absolute().inset_0().flex().items_center().justify_center().child(
            chip()
                .gap(px(10.))
                .px(px(12.))
                .child(div().font_weight(FontWeight::BOLD).text_color(rgb(GREEN)).child(s.time.clone()))
                .child(div().w(px(1.)).h(px(14.)).bg(rgb(BORDER)))
                .child(s.date.clone()),
        );

        let tools = chip()
            .gap(px(12.))
            .child(
                icon(glyph::CLIPBOARD, SOFT)
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, _| ipc::send("clip")),
            )
            .child(icon(glyph::BELL, SOFT));

        let temp = s.temp.map(|t| {
            reading(glyph::TEMP, if t >= 80 { URGENT } else { SOFT }, format!("{t}°"))
        });
        let battery = s.battery.map(|(percent, plugged)| {
            let color = if percent <= 20 && !plugged { URGENT } else { GREEN };
            reading(if plugged { glyph::CHARGING } else { glyph::BATTERY }, color, format!("{percent}%"))
        });

        let net = if s.wifi {
            icon(glyph::WIFI, GREEN)
        } else if s.ethernet {
            icon(glyph::ETHERNET, GREEN)
        } else {
            icon(glyph::WIFI_OFF, SOFT)
        };
        let bluetooth = if s.bluetooth { glyph::BLUETOOTH } else { glyph::BLUETOOTH_OFF };
        let volume = if s.muted { glyph::VOLUME_OFF } else { glyph::VOLUME };
        let line = window.line_height();

        let toggles = chip()
            .gap(px(14.))
            .px(px(11.))
            .child(
                net.cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, _| ipc::send("net")),
            )
            .child(icon(bluetooth, SOFT))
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

        let right = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(tools)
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
