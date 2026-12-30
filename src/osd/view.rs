//! OSD drawing, following the Figma frames
//! (OSD · Volume / Muted / Battery).

use gpui::{prelude::*, *};

/// SVG asset paths, served by `crate::assets`.
pub mod icon {
    pub const VOLUME: &str = "icons/volume-high.svg";
    pub const VOLUME_OFF: &str = "icons/volume-off.svg";
    pub const BRIGHTNESS: &str = "icons/brightness-6.svg";
    pub const MIC: &str = "icons/microphone.svg";
    pub const MIC_OFF: &str = "icons/microphone-off.svg";
    pub const LEAF: &str = "icons/leaf.svg";
    pub const SCALE: &str = "icons/scale-balance.svg";
    pub const BOLT: &str = "icons/flash.svg";
    pub const PLUG: &str = "icons/power-plug.svg";
    pub const BATTERY: &str = "icons/battery.svg";
}

const BG: u32 = 0x171c1e;
const BORDER: u32 = 0x333e42;
const TEXT: u32 = 0xeaf1ed;
const SOFT: u32 = 0xa6b3b6;
const GREEN: u32 = 0xc4f494;
const TRACK: u32 = 0x252d30;

const FONT: &str = "JetBrains Mono";

pub const LEVEL: (f32, f32) = (316., 84.);
pub const COMPACT: (f32, f32) = (176., 60.);

#[derive(Clone)]
pub enum Osd {
    /// Volume, microphone, brightness: device name, percentage and meter.
    Level {
        icon: &'static str,
        percent: u32,
        device: String,
    },
    /// Same layout with an empty meter and "Muted".
    Muted { icon: &'static str, device: String },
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

fn glyph_slot(glyph: &'static str, side: f32, on: bool) -> Div {
    div()
        .size(px(side))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(
            svg()
                .path(glyph)
                .size(px(side * 2. / 3.))
                .text_color(rgb(if on { GREEN } else { SOFT })),
        )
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

fn level(
    glyph: &'static str,
    value: String,
    value_color: u32,
    fill: Option<u32>,
    device: &str,
) -> Div {
    let heading = div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .line_height(px(16.))
        .font_weight(FontWeight::BOLD)
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(12.))
                .text_color(rgb(TEXT))
                .child(device.to_string()),
        )
        .child(
            div()
                .flex_none()
                .text_size(px(11.))
                .text_color(rgb(value_color))
                .child(value),
        );
    let meter = div()
        .w_full()
        .h(px(5.))
        .bg(rgb(TRACK))
        .children(fill.map(|p| {
            div()
                .h_full()
                .w(relative(p.min(100) as f32 / 100.))
                .bg(rgb(GREEN))
        }));
    frame().child(glyph_slot(glyph, 42., fill.is_some())).child(
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(heading)
            .child(meter),
    )
}

impl Render for OsdView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        match &self.osd {
            Osd::Level {
                icon,
                percent,
                device,
            } => level(icon, format!("{percent}%"), GREEN, Some(*percent), device),
            Osd::Muted { icon, device } => level(icon, "Muted".into(), SOFT, None, device),
            Osd::Status { icon, text } => frame().child(glyph_slot(icon, 36., true)).child(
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
