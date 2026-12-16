//! Notification toast drawing, following the Figma frame
//! (Notification · Screenshot saved).

use super::{Event, Note, Tx};
use gpui::{prelude::*, *};

const BG: u32 = 0x171c1e;
const BORDER: u32 = 0x333e42;
const TEXT: u32 = 0xeaf1ed;
const SOFT: u32 = 0xa6b3b6;
const MUTED: u32 = 0x8c9da1;
const GREEN: u32 = 0xc4f494;
const TILE_BG: u32 = 0x2a382d;
const TILE_BORDER: u32 = 0x526b50;

const FONT: &str = "JetBrains Mono";
const NERD: &str = "JetBrainsMono Nerd Font";
const BELL: &str = "\u{f0f3}";

pub const TOAST_W: f32 = 408.;
pub const TOAST_H: f32 = 97.;
pub const GAP: f32 = 8.;
pub const MAX: usize = 4;

pub struct Toasts {
    pub notes: Vec<Note>,
    pub tx: Tx,
}

impl Render for Toasts {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let tx = self.tx.clone();
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(GAP))
            .children(self.notes.iter().map(move |n| {
                let (tx, id) = (tx.clone(), n.id);

                let header = div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(10.))
                    .line_height(px(15.))
                    .text_color(rgb(MUTED))
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .truncate()
                            .child(n.app.to_uppercase()),
                    )
                    .child(div().flex_none().child("Just now"));

                // the app's own icon; a bell when the app sent none
                let app_icon = match &n.icon {
                    Some(path) => div().child(img(path.clone()).size(px(28.))),
                    None => div()
                        .font_family(NERD)
                        .text_size(px(18.))
                        .text_color(rgb(GREEN))
                        .child(BELL),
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
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(tile)
                            .child(text),
                    )
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        let _ = tx.unbounded_send(Event::Close(id));
                    })
            }))
    }
}
