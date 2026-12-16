//! OSD drawing, following the Figma frames
//! (OSD · Volume / Muted / Battery).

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
