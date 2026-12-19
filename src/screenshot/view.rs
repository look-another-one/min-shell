//! One overlay per output: the frozen image, dimmed, with the selection cut out of the dimming.

use super::{Session, capture::Capture, save};
use gpui::{
    Context, FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ObjectFit, Pixels, Point, RenderImage, Size, Window, div, img, prelude::*, px, rgb, rgba,
};
use image::RgbaImage;
use std::{rc::Rc, sync::Arc};

const FONT: &str = "JetBrainsMono Nerd Font";
const BG: u32 = 0x171c1e;
const BORDER: u32 = 0x333e42;
const TEXT: u32 = 0xeaf1ed;
const SOFT: u32 = 0xa6b3b6;
const GREEN: u32 = 0xc4f494;
const DIM: u32 = 0x0000008c;

/// Smaller than this (in window pixels) is a click, not a selection.
const MIN: f32 = 4.;

/// x, y, width, height.
type Rect = (f32, f32, f32, f32);

pub struct Overlay {
    /// What is drawn: BGRA, the order GPUI draws.
    image: Arc<RenderImage>,
    /// What is cropped and saved.
    pixels: RgbaImage,
    /// Where the drag started and where it is now, in window pixels.
    drag: Option<(f32, f32, f32, f32)>,
    focus: FocusHandle,
    session: Rc<Session>,
}

impl Overlay {
    pub fn new(capture: Capture, focus: FocusHandle, session: Rc<Session>) -> Self {
        let mut bgra = capture.image.clone();
        bgra.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
        Self {
            image: Arc::new(RenderImage::new(vec![image::Frame::new(bgra)])),
            pixels: capture.image,
            drag: None,
            focus,
            session,
        }
    }

    /// The selection in this output's own pixels, which are not the window's
    /// pixels when the output is scaled.
    fn pixel_rect(&self, view: Size<Pixels>, (x, y, w, h): Rect) -> (u32, u32, u32, u32) {
        let (iw, ih) = (self.pixels.width(), self.pixels.height());
        if iw == 0 || ih == 0 {
            return (0, 0, 0, 0);
        }
        let sx = iw as f32 / view.width.as_f32();
        let sy = ih as f32 / view.height.as_f32();
        let left = ((x * sx).round() as u32).min(iw - 1);
        let top = ((y * sy).round() as u32).min(ih - 1);
        let width = ((w * sx).round() as u32).clamp(1, iw - left);
        let height = ((h * sy).round() as u32).clamp(1, ih - top);
        (left, top, width, height)
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.session.close(window, cx);
    }

    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if ev.keystroke.key == "escape" {
            self.cancel(window, cx);
        }
    }

    fn press(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (x, y) = inside(ev.position, window.viewport_size());
        self.drag = Some((x, y, x, y));
        cx.notify();
    }

    fn motion(&mut self, ev: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(d) = &mut self.drag {
            (d.2, d.3) = inside(ev.position, window.viewport_size());
            cx.notify();
        }
    }

    fn release(&mut self, ev: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut d) = self.drag.take() else {
            return;
        };
        let view = window.viewport_size();
        (d.2, d.3) = inside(ev.position, view);
        let rect = rect(d);
        if rect.2 < MIN || rect.3 < MIN {
            return cx.notify();
        }
        let (x, y, w, h) = self.pixel_rect(view, rect);
        let crop = image::imageops::crop_imm(&self.pixels, x, y, w, h).to_image();
        self.session.close(window, cx);
        save::spawn(crop);
    }
}

/// Keeps a position on the output; a drag can leave it while the button is down.
fn inside(p: Point<Pixels>, view: Size<Pixels>) -> (f32, f32) {
    (
        p.x.as_f32().clamp(0., view.width.as_f32()),
        p.y.as_f32().clamp(0., view.height.as_f32()),
    )
}

fn rect((x0, y0, x1, y1): (f32, f32, f32, f32)) -> Rect {
    (x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs())
}

fn dim(x: f32, y: f32, w: f32, h: f32) -> gpui::Div {
    div()
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(w.max(0.)))
        .h(px(h.max(0.)))
        .bg(rgba(DIM))
}

fn tag(text: String) -> gpui::Div {
    div()
        .px(px(8.))
        .py(px(3.))
        .bg(rgb(BG))
        .border_1()
        .border_color(rgb(BORDER))
        .text_size(px(11.))
        .line_height(px(16.))
        .text_color(rgb(TEXT))
        .child(text)
}

impl Render for Overlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = window.viewport_size();
        let (vw, vh) = (view.width.as_f32(), view.height.as_f32());

        let root = div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _: &MouseDownEvent, window, cx| this.cancel(window, cx)),
            )
            .on_mouse_move(cx.listener(Self::motion))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::release))
            .relative()
            .size_full()
            .cursor_crosshair()
            .font_family(FONT)
            .child(
                img(self.image.clone())
                    .size_full()
                    .object_fit(ObjectFit::Fill),
            );

        let Some(d) = self.drag else {
            return root.child(dim(0., 0., vw, vh)).child(
                div()
                    .absolute()
                    .top(px(24.))
                    .left(px(0.))
                    .w(px(vw))
                    .flex()
                    .justify_center()
                    .child(
                        tag("Drag to select a region · Esc to cancel".into()).text_color(rgb(SOFT)),
                    ),
            );
        };

        let (x, y, w, h) = rect(d);
        let (_, _, pw, ph) = self.pixel_rect(view, (x, y, w, h));
        // above the selection, or inside it when it touches the top edge
        let label_y = if y >= 26. { y - 26. } else { y + 4. };
        root.child(dim(0., 0., vw, y))
            .child(dim(0., y + h, vw, vh - y - h))
            .child(dim(0., y, x, h))
            .child(dim(x + w, y, vw - x - w, h))
            .child(
                div()
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(w))
                    .h(px(h))
                    .border_1()
                    .border_color(rgb(GREEN)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(x))
                    .top(px(label_y))
                    .child(tag(format!("{pw} × {ph}"))),
            )
    }
}
