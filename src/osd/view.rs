//! OSD and notification drawing, following the Figma frames
//! (OSD · Volume / Muted / Battery, Notification · Screenshot saved).

use super::{Event, Note, Tx};
use gpui::{prelude::*, *};

/// Nerd Font glyphs (Font Awesome range).
pub mod icon {
    pub const VOLUME: &str = "\u{f028}";
    pub const VOLUME_OFF: &str = "\u{f026}";
    pub const BRIGHTNESS: &str = "\u{f185}";
    pub const MIC: &str = "\u{f130}";
    pub const MIC_OFF: &str = "\u{f131}";
    pub const LEAF: &str = "\u{f06c}";
    pub const SCALE: &str = "\u{f24e}";
    pub const BOLT: &str = "\u{f0e7}";
    pub const PLUG: &str = "\u{f1e6}";
    pub const BATTERY: &str = "\u{f240}";
    pub const BELL: &str = "\u{f0f3}";
}

const BG: u32 = 0x171c1e;
const BORDER: u32 = 0x333e42;
const TEXT: u32 = 0xeaf1ed;
const SOFT: u32 = 0xa6b3b6;
const MUTED: u32 = 0x8c9da1;
const GREEN: u32 = 0xc4f494;
const TRACK: u32 = 0x252d30;
const TILE_BG: u32 = 0x2a382d;
const TILE_BORDER: u32 = 0x526b50;

const FONT: &str = "JetBrains Mono";
const NERD: &str = "JetBrainsMono Nerd Font";

pub const LEVEL: (f32, f32) = (316., 84.);
pub const COMPACT: (f32, f32) = (176., 60.);
pub const TOAST_W: f32 = 408.;
pub const TOAST_H: f32 = 97.;
pub const GAP: f32 = 8.;
pub const MAX: usize = 4;

#[derive(Clone)]
pub enum Osd {
    /// Volume, microphone, brightness: label, percentage, meter and device name.
    Level { icon: &'static str, label: &'static str, percent: u32, device: String },
    /// Same layout with an empty meter and "Muted".
    Muted { icon: &'static str, label: &'static str, device: String },
    /// Small one-line OSD: power profile, charger.
    Status { icon: &'static str, text: String },
}

impl Osd {
    pub fn compact(&self) -> bool {
        matches!(self, Osd::Status { .. })
    }

    pub fn size(&self) -> (f32, f32) {
        if self.compact() { COMPACT } else { LEVEL }
    }
}

pub struct OsdView {
    pub osd: Osd,
}

fn tile(glyph: &'static str, side: f32, on: bool) -> Div {
    div()
        .size(px(side))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgb(if on { TILE_BG } else { TRACK }))
        .border_1()
        .border_color(rgb(if on { TILE_BORDER } else { BORDER }))
        .font_family(NERD)
        .text_size(px(18.))
        .text_color(rgb(if on { GREEN } else { SOFT }))
        .child(glyph)
}

fn frame() -> Div {
    div()
        .size_full()
        .flex()
        .items_center()
        .gap(px(11.))
        .px(px(12.))
        .bg(rgb(BG))
        .border_1()
        .border_color(rgb(BORDER))
        .font_family(FONT)
}

fn level(glyph: &'static str, label: &str, value: String, value_color: u32, fill: Option<u32>, device: &str) -> Div {
    let heading = div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .line_height(px(16.))
        .font_weight(FontWeight::BOLD)
        .child(div().text_size(px(12.)).text_color(rgb(TEXT)).child(label.to_string()))
        .child(div().text_size(px(11.)).text_color(rgb(value_color)).child(value));
    let meter = div().w_full().h(px(5.)).bg(rgb(TRACK)).children(
        fill.map(|p| div().h_full().w(relative(p.min(100) as f32 / 100.)).bg(rgb(GREEN))),
    );
    let device = div()
        .truncate()
        .text_size(px(10.))
        .line_height(px(14.))
        .text_color(rgb(MUTED))
        .child(device.to_string());
    frame().child(tile(glyph, 42., fill.is_some())).child(
        div().flex_1().min_w_0().flex().flex_col().gap(px(5.)).child(heading).child(meter).child(device),
    )
}

impl Render for OsdView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        match &self.osd {
            Osd::Level { icon, label, percent, device } => {
                level(icon, label, format!("{percent}%"), GREEN, Some(*percent), device)
            }
            Osd::Muted { icon, label, device } => level(icon, label, "Muted".into(), SOFT, None, device),
            Osd::Status { icon, text } => frame().child(tile(icon, 36., true)).child(
                div()
                    .whitespace_nowrap()
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(TEXT))
                    .child(text.clone()),
            ),
        }
    }
}

pub struct Toasts {
    pub notes: Vec<Note>,
    pub tx: Tx,
}

impl Render for Toasts {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let tx = self.tx.clone();
        div().size_full().flex().flex_col().gap(px(GAP)).children(self.notes.iter().map(move |n| {
            let (tx, id) = (tx.clone(), n.id);

            let header = div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .text_size(px(10.))
                .line_height(px(15.))
                .text_color(rgb(MUTED))
                .child(div().font_weight(FontWeight::BOLD).truncate().child(n.app.to_uppercase()))
                .child(div().flex_none().child("Just now"));

            // the app's own icon; a bell when the app sent none
            let app_icon = match &n.icon {
                Some(path) => div().child(img(path.clone()).size(px(28.))),
                None => div().font_family(NERD).text_size(px(18.)).text_color(rgb(GREEN)).child(icon::BELL),
            };
            let tile = div()
                .size(px(42.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(TILE_BG))
                .border_1()
                .border_color(rgb(TILE_BORDER))
                .child(app_icon);

            let text = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .truncate()
                        .text_size(px(15.))
                        .line_height(px(20.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(TEXT))
                        .child(n.summary.clone()),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(11.))
                        .line_height(px(16.))
                        .text_color(rgb(SOFT))
                        .child(n.body.clone()),
                );

            div()
                .h(px(TOAST_H))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(12.))
                .px(px(14.))
                .py(px(13.))
                .overflow_hidden()
                .bg(rgb(BG))
                .border_1()
                .border_color(rgb(BORDER))
                .font_family(FONT)
                .child(header)
                .child(div().w_full().flex().items_center().gap(px(10.)).child(tile).child(text))
                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                    let _ = tx.unbounded_send(Event::Close(id));
                })
        }))
    }
}
