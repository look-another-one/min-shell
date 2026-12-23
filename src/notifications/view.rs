//! Notification toast drawing, following the Figma frame
//! (Notification · Screenshot saved), plus buttons and a countdown.

use super::{Event, Note, Reason, Tx, Urgency, text};
use gpui::{prelude::*, *};
use std::time::Instant;

const BG: u32 = 0x171c1e;
const BORDER: u32 = 0x333e42;
const TEXT: u32 = 0xeaf1ed;
const SOFT: u32 = 0xa6b3b6;
const MUTED: u32 = 0x8c9da1;
const GREEN: u32 = 0xc4f494;
const RED: u32 = 0xf08080;
const TILE_BG: u32 = 0x2a382d;
const TILE_BORDER: u32 = 0x526b50;
const HOVER: u32 = 0x364a39;

const FONT: &str = "JetBrains Mono";
const NERD: &str = "JetBrainsMono Nerd Font";
const BELL: &str = "\u{f0f3}";

pub const TOAST_W: f32 = 408.;
pub const GAP: f32 = 8.;
/// Toasts on screen at once; the rest wait for a free slot.
pub const MAX: usize = 4;

/// Characters of the body that fit on a line, and lines it may take.
const LINE_CHARS: usize = 46;
const MAX_LINES: usize = 3;
const LINE_H: f32 = 16.;
const BUTTON_H: f32 = 26.;
/// Gap above the buttons.
const ROW_GAP: f32 = 12.;
const MAX_BUTTONS: usize = 4;

/// The keys that are not buttons: the click on the toast itself, and a reply field we lack.
fn is_button(key: &str) -> bool {
    key != "default" && key != "inline-reply"
}

fn buttons(n: &Note) -> impl Iterator<Item = &(String, String)> {
    n.actions
        .iter()
        .filter(|(key, _)| is_button(key))
        .take(MAX_BUTTONS)
}

fn body_lines(n: &Note) -> usize {
    text::lines(&n.body, LINE_CHARS).min(MAX_LINES)
}

/// The toast's height, which the window must have before anything is drawn.
/// A one-line toast is the Figma 97: padding 26, border 2, header 15, gap 12, tile 42.
pub fn height(n: &Note) -> f32 {
    let text = 22. + body_lines(n) as f32 * LINE_H;
    let mut h = 26. + 2. + 15. + 12. + text.max(42.);
    if buttons(n).next().is_some() {
        h += ROW_GAP + BUTTON_H;
    }
    h
}

fn age(born: Instant, now: Instant) -> String {
    match now.saturating_duration_since(born).as_secs() {
        0..60 => "Just now".into(),
        s @ 60..3600 => format!("{} min ago", s / 60),
        s => format!("{} h ago", s / 3600),
    }
}

pub struct Toasts {
    pub notes: Vec<Note>,
    pub tx: Tx,
}

fn send(tx: &Tx, event: Event) {
    let _ = tx.unbounded_send(event);
}

fn toast(n: &Note, tx: &Tx, now: Instant) -> impl IntoElement + use<> {
    let id = n.id;
    let critical = n.urgency == Urgency::Critical;
    let accent = if critical { RED } else { GREEN };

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
        .child(div().flex_none().child(age(n.born, now)));

    // the app's picture, a file it sent, its icon, or a bell when it sent none
    let tile = div()
        .size(px(42.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .bg(rgb(TILE_BG))
        .border_1()
        .border_color(rgb(if critical { RED } else { TILE_BORDER }))
        .child(match (&n.image, &n.icon) {
            (Some(image), _) => div().child(
                img(image.clone())
                    .size(px(40.))
                    .object_fit(ObjectFit::Cover),
            ),
            (None, Some(path)) if n.photo => div().child(
                img(path.clone())
                    .size(px(40.))
                    .object_fit(ObjectFit::Cover),
            ),
            (None, Some(path)) => div().child(img(path.clone()).size(px(28.))),
            (None, None) => div()
                .font_family(NERD)
                .text_size(px(18.))
                .text_color(rgb(accent))
                .child(BELL),
        });

    let mut words = div()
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
        );
    let lines = body_lines(n);
    if lines > 0 {
        words = words.child(
            div()
                .h(px(lines as f32 * LINE_H))
                .overflow_hidden()
                .line_clamp(lines)
                .text_size(px(11.))
                .line_height(px(LINE_H))
                .text_color(rgb(SOFT))
                .child(n.body.clone()),
        );
    }

    let mut card = div()
        .id(("toast", id as usize))
        .relative()
        .h(px(height(n)))
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(px(12.))
        .px(px(14.))
        .py(px(13.))
        .overflow_hidden()
        .bg(rgb(BG))
        .border_1()
        .border_color(rgb(if critical { RED } else { BORDER }))
        .font_family(FONT)
        .child(header)
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(tile)
                .child(words),
        );

    if buttons(n).next().is_some() {
        card = card.child(div().w_full().flex().gap(px(6.)).children(buttons(n).enumerate().map(
            |(i, (key, label))| {
                let (tx, key) = (tx.clone(), key.clone());
                div()
                    .id(("action", id as usize * MAX_BUTTONS + i))
                    .flex_1()
                    .min_w_0()
                    .h(px(BUTTON_H))
                    .flex()
                    .items_center()
                    .justify_center()
                    .truncate()
                    .cursor_pointer()
                    .text_size(px(11.))
                    .text_color(rgb(TEXT))
                    .bg(rgb(TILE_BG))
                    .border_1()
                    .border_color(rgb(TILE_BORDER))
                    .hover(|s| s.bg(rgb(HOVER)))
                    .child(label.clone())
                    // the toast below must not also take this click
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        send(&tx, Event::Action(id, key.clone()));
                        cx.stop_propagation();
                    })
            },
        )));
    }

    // time left; a critical toast that never runs out shows a full bar
    let progress = match n.clock {
        Some(clock) => Some(clock.fraction(now)),
        None if critical => Some(1.),
        None => None,
    };
    if let Some(fraction) = progress {
        card = card.child(
            div()
                .absolute()
                .left(px(0.))
                .bottom(px(0.))
                .h(px(2.))
                .w(relative(fraction))
                .bg(rgb(accent)),
        );
    }

    let has_default = n.actions.iter().any(|(key, _)| key == "default");
    let (left, right, over) = (tx.clone(), tx.clone(), tx.clone());
    card.on_hover(move |hovered, _, _| send(&over, Event::Hover(id, *hovered)))
        // a click is the app's default action when it has one, else it just dismisses
        .on_mouse_down(MouseButton::Left, move |_, _, _| {
            send(
                &left,
                if has_default {
                    Event::Action(id, "default".into())
                } else {
                    Event::Close(id, Reason::Dismissed)
                },
            )
        })
        .on_mouse_down(MouseButton::Right, move |_, _, _| {
            send(&right, Event::Close(id, Reason::Dismissed))
        })
}

impl Render for Toasts {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // the bars move, so draw again for as long as one of them is counting down
        if self
            .notes
            .iter()
            .any(|n| n.clock.is_some_and(|c| c.frozen.is_none()))
        {
            window.request_animation_frame();
        }
        let now = Instant::now();
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(GAP))
            .children(self.notes.iter().map(|n| toast(n, &self.tx, now)))
    }
}
