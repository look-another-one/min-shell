//! One overlay per output: the frozen image, dimmed. Drag to select a region, then
//! annotate it with the toolbar or the keyboard.

use super::{
    Session,
    annotate::{self, Draft, Point as Spot, Tool},
    capture::Capture,
    save::{self, Output},
};
use gpui::{
    Context, ElementId, FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ObjectFit, Pixels, Point, RenderImage, Size, Stateful, Window, div, img,
    prelude::*, px, rgb, rgba,
};
use std::{rc::Rc, sync::Arc};

const FONT: &str = "JetBrainsMono Nerd Font";
const BG: u32 = 0x171c1e;
const BORDER: u32 = 0x333e42;
const TEXT: u32 = 0xeaf1ed;
const SOFT: u32 = 0xa6b3b6;
const GREEN: u32 = 0xc4f494;
const SEL: u32 = 0x28362a;
const HOVER: u32 = 0x232a2d;
const DIM: u32 = 0x0000008c;

/// Keys 1 to 6.
const COLORS: [u32; 6] = [0xff5555, 0xffd43b, GREEN, 0x4dabf7, 0xffffff, 0x000000];

/// Smaller than this (in window pixels) is a click, not a selection.
const MIN: f32 = 4.;

/// x, y, width, height.
type Rect = (f32, f32, f32, f32);

/// A finished mark, ready to draw and to export.
struct Mark {
    x: u32,
    y: u32,
    image: Arc<RenderImage>,
    number: bool,
}

/// Finished marks as (left, top, BGRA pixels, width), oldest first.
fn layers(marks: &[Mark]) -> impl Iterator<Item = (u32, u32, &[u8], u32)> {
    marks.iter().filter_map(|m| {
        let width = m.image.size(0).width.0 as u32;
        Some((m.x, m.y, m.image.as_bytes(0)?, width))
    })
}

/// The state after a region was chosen.
struct Edit {
    /// The selection in window pixels and in the frame's pixels.
    area: Rect,
    crop: (u32, u32, u32, u32),
    tool: Tool,
    color: u32,
    /// Stroke width in window pixels, before the per-tool factor.
    size: f32,
    marks: Vec<Mark>,
    undone: Vec<Mark>,
    draft: Option<Draft>,
    /// The draft's bitmap; redrawn at most once per frame.
    live: Option<Mark>,
    stale: bool,
}

pub struct Overlay {
    /// The frozen frame in BGRA: drawn, pixelated and cropped from this one buffer.
    image: Arc<RenderImage>,
    width: u32,
    height: u32,
    /// Where the selection drag started and where it is now, in window pixels.
    drag: Option<(f32, f32, f32, f32)>,
    edit: Option<Edit>,
    focus: FocusHandle,
    session: Rc<Session>,
}

impl Overlay {
    pub fn new(capture: Capture, focus: FocusHandle, session: Rc<Session>) -> Self {
        let (width, height) = capture.bgra.dimensions();
        Self {
            image: Arc::new(RenderImage::new(vec![image::Frame::new(capture.bgra)])),
            width,
            height,
            drag: None,
            edit: None,
            focus,
            session,
        }
    }

    /// Window pixels to frame pixels; they differ when the output is scaled.
    fn scale(&self, view: Size<Pixels>) -> (f32, f32) {
        (
            self.width as f32 / view.width.as_f32(),
            self.height as f32 / view.height.as_f32(),
        )
    }

    fn spot(&self, p: Point<Pixels>, view: Size<Pixels>) -> Spot {
        let (x, y) = inside(p, view);
        let (sx, sy) = self.scale(view);
        (x * sx, y * sy)
    }

    fn pixel_rect(&self, view: Size<Pixels>, (x, y, w, h): Rect) -> (u32, u32, u32, u32) {
        let (iw, ih) = (self.width, self.height);
        if iw == 0 || ih == 0 {
            return (0, 0, 0, 0);
        }
        let (sx, sy) = self.scale(view);
        let left = ((x * sx).round() as u32).min(iw - 1);
        let top = ((y * sy).round() as u32).min(ih - 1);
        let width = ((w * sx).round() as u32).clamp(1, iw - left);
        let height = ((h * sy).round() as u32).clamp(1, ih - top);
        (left, top, width, height)
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.session.close(window, cx);
    }

    /// The overlay that holds the selection, if it is another one than this.
    fn editor(&self) -> Option<gpui::WindowHandle<Overlay>> {
        match self.edit {
            Some(_) => None,
            None => self.session.editor.get()?.downcast::<Overlay>(),
        }
    }

    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // the compositor picks which output gets the keyboard, not us
        if let Some(editor) = self.editor() {
            let ev = ev.clone();
            let _ = editor.update(cx, |this, window, cx| this.key(&ev, window, cx));
            // the editor could not close this window while it was busy with the key
            if self.session.done.get() {
                window.remove_window();
            }
            return;
        }

        let key = ev.keystroke.key.as_str();
        let mods = ev.keystroke.modifiers;
        match (key, mods.control) {
            ("escape", _) => return self.cancel(window, cx),
            ("enter" | "space", _) => return self.finish(Output::Done, window, cx),
            ("c", true) => return self.finish(Output::Copy, window, cx),
            ("s", true) => return self.finish(Output::Save, window, cx),
            _ => {}
        }
        let Some(edit) = &mut self.edit else {
            return;
        };
        if mods.control {
            return;
        }
        if let Some(tool) = Tool::from_key(key) {
            edit.tool = tool;
        } else if key == "u" {
            self.undo(mods.shift);
        } else if key == "[" {
            edit.size = (edit.size - 1.).max(1.);
        } else if key == "]" {
            edit.size = (edit.size + 1.).min(20.);
        } else if let Some(&color) = key
            .parse::<usize>()
            .ok()
            .and_then(|n| COLORS.get(n.wrapping_sub(1)))
        {
            edit.color = color;
        }
        cx.notify();
    }

    /// Takes back the last mark, or with `redo` puts it back.
    fn undo(&mut self, redo: bool) {
        let Some(edit) = &mut self.edit else {
            return;
        };
        let (from, to) = if redo {
            (&mut edit.undone, &mut edit.marks)
        } else {
            (&mut edit.marks, &mut edit.undone)
        };
        to.extend(from.pop());
    }

    fn press(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let view = window.viewport_size();
        let spot = self.spot(ev.position, view);
        let scale = self.scale(view).0;
        if let Some(edit) = &mut self.edit {
            let factor = match edit.tool {
                Tool::Highlighter => 4.,
                _ => 1.,
            };
            let number = 1 + edit.marks.iter().filter(|m| m.number).count() as u32;
            edit.draft = Some(Draft {
                tool: edit.tool,
                color: edit.color,
                width: edit.size * factor * scale,
                number,
                points: vec![spot],
            });
            edit.stale = true;
        } else if self.session.editor.get().is_none() {
            // once one output has a selection, the others are only a backdrop
            let (x, y) = inside(ev.position, view);
            self.drag = Some((x, y, x, y));
        }
        cx.notify();
    }

    fn motion(&mut self, ev: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let view = window.viewport_size();
        let spot = self.spot(ev.position, view);
        if let Some(edit) = &mut self.edit {
            if let Some(draft) = &mut edit.draft {
                draft.drag(spot, ev.modifiers.shift);
                edit.stale = true;
                cx.notify();
            }
        } else if let Some(d) = &mut self.drag {
            (d.2, d.3) = inside(ev.position, view);
            cx.notify();
        }
    }

    fn release(&mut self, ev: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let view = window.viewport_size();
        if self.edit.is_some() {
            self.redraw(window);
            if let Some(edit) = &mut self.edit {
                edit.draft = None;
                if let Some(mark) = edit.live.take() {
                    edit.marks.push(mark);
                    edit.undone.clear();
                }
            }
            return cx.notify();
        }
        let Some(mut d) = self.drag.take() else {
            return;
        };
        (d.2, d.3) = inside(ev.position, view);
        let area = rect(d);
        if area.2 < MIN || area.3 < MIN {
            return cx.notify();
        }
        self.edit = Some(Edit {
            area,
            crop: self.pixel_rect(view, area),
            tool: Tool::Arrow,
            color: COLORS[0],
            size: 3.,
            marks: Vec::new(),
            undone: Vec::new(),
            draft: None,
            live: None,
            stale: false,
        });
        self.session.editor.set(Some(window.window_handle()));
        cx.notify();
    }

    /// Rasterizes the draft if it changed, and frees the bitmap it replaces.
    fn redraw(&mut self, window: &mut Window) {
        let frame = (self.width, self.height);
        let Some(edit) = &mut self.edit else {
            return;
        };
        if !std::mem::take(&mut edit.stale) {
            return;
        }
        let Some(draft) = &edit.draft else {
            return;
        };
        let new = self
            .image
            .as_bytes(0)
            .and_then(|base| draft.rasterize(base, frame, layers(&edit.marks)))
            .map(|b| Mark {
                x: b.x,
                y: b.y,
                number: draft.tool == Tool::Number,
                image: Arc::new(RenderImage::new(vec![image::Frame::new(b.image)])),
            });
        if let Some(old) = std::mem::replace(&mut edit.live, new) {
            let _ = window.drop_image(old.image);
        }
    }

    /// Crops, blends the marks and hands the result to `save`.
    fn finish(&mut self, output: Output, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = &self.edit else {
            return;
        };
        let marks = layers(&edit.marks);
        let shot = self
            .image
            .as_bytes(0)
            .and_then(|base| annotate::export(base, self.width, edit.crop, marks));
        self.session.close(window, cx);
        match shot {
            Some(shot) => save::spawn(shot, output),
            None => save::failed("cannot crop the selection"),
        }
    }

    /// A mark's bitmap, placed on the window relative to `(ox, oy)`.
    fn layer(&self, mark: &Mark, view: Size<Pixels>, (ox, oy): (f32, f32)) -> impl IntoElement + use<> {
        let (sx, sy) = self.scale(view);
        let size = mark.image.size(0);
        div()
            .absolute()
            .left(px(mark.x as f32 / sx - ox))
            .top(px(mark.y as f32 / sy - oy))
            .w(px(size.width.0 as f32 / sx))
            .h(px(size.height.0 as f32 / sy))
            .child(
                img(mark.image.clone())
                    .size_full()
                    .object_fit(ObjectFit::Fill),
            )
    }

    /// The editor's toolbar: cancel, history, tools, colors, size and the outputs.
    fn toolbar(&self, edit: &Edit, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut row = div()
            // buttons must not start a drawing underneath
            .occlude()
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(4.))
            .bg(rgb(BG))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded_lg()
            .text_size(px(11.))
            .text_color(rgb(TEXT))
            .child(
                button("cancel", "Cancel", false)
                    .on_click(cx.listener(|this, _, window, cx| this.cancel(window, cx))),
            )
            .child(sep())
            .child(button("undo", "Undo", false).on_click(cx.listener(|this, _, _, cx| {
                this.undo(false);
                cx.notify();
            })))
            .child(button("redo", "Redo", false).on_click(cx.listener(|this, _, _, cx| {
                this.undo(true);
                cx.notify();
            })))
            .child(sep());

        for (i, tool) in Tool::ALL.into_iter().enumerate() {
            row = row.child(button(("tool", i), tool.name(), edit.tool == tool).on_click(
                cx.listener(move |this, _, _, cx| {
                    if let Some(edit) = &mut this.edit {
                        edit.tool = tool;
                    }
                    cx.notify();
                }),
            ));
        }
        row = row.child(sep());

        for (i, color) in COLORS.into_iter().enumerate() {
            row = row.child(
                div()
                    .id(("color", i))
                    .size(px(16.))
                    .mx(px(2.))
                    .rounded_full()
                    .cursor_pointer()
                    .bg(rgb(color))
                    .border_2()
                    .border_color(rgb(if edit.color == color { TEXT } else { BORDER }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(edit) = &mut this.edit {
                            edit.color = color;
                        }
                        cx.notify();
                    })),
            );
        }

        row.child(sep())
            .child(button("smaller", "−", false).on_click(cx.listener(|this, _, _, cx| {
                if let Some(edit) = &mut this.edit {
                    edit.size = (edit.size - 1.).max(1.);
                }
                cx.notify();
            })))
            .child(div().w(px(18.)).flex().justify_center().child(format!("{}", edit.size)))
            .child(button("bigger", "+", false).on_click(cx.listener(|this, _, _, cx| {
                if let Some(edit) = &mut this.edit {
                    edit.size = (edit.size + 1.).min(20.);
                }
                cx.notify();
            })))
            .child(sep())
            .child(button("copy", "Copy", false).on_click(cx.listener(|this, _, window, cx| {
                this.finish(Output::Copy, window, cx)
            })))
            .child(button("save", "Save", false).on_click(cx.listener(|this, _, window, cx| {
                this.finish(Output::Save, window, cx)
            })))
            .child(
                button("done", "Done", true)
                    .on_click(cx.listener(|this, _, window, cx| this.finish(Output::Done, window, cx))),
            )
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

fn button(id: impl Into<ElementId>, label: &'static str, on: bool) -> Stateful<gpui::Div> {
    div()
        .id(id)
        .px(px(8.))
        .h(px(24.))
        .flex()
        .items_center()
        .rounded_md()
        .cursor_pointer()
        .text_color(rgb(if on { GREEN } else { TEXT }))
        .bg(rgb(if on { SEL } else { BG }))
        .hover(|s| s.bg(rgb(HOVER)))
        .child(label)
}

fn sep() -> gpui::Div {
    div().w(px(1.)).h(px(16.)).mx(px(4.)).bg(rgb(BORDER))
}

/// Something centered across the screen, `top` pixels down.
fn centered(top: f32, width: f32) -> gpui::Div {
    div()
        .absolute()
        .top(px(top))
        .left(px(0.))
        .w(px(width))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(6.))
}

impl Render for Overlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.redraw(window);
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

        let area = self
            .edit
            .as_ref()
            .map(|e| e.area)
            .or_else(|| self.drag.map(rect));
        let Some((x, y, w, h)) = area else {
            // an output without the selection stays quiet
            let hint = self.session.editor.get().is_none();
            return root.child(dim(0., 0., vw, vh)).when(hint, |root| {
                root.child(centered(24., vw).child(
                    tag("Drag to select a region · Esc to cancel".into()).text_color(rgb(SOFT)),
                ))
            });
        };

        // the marks, cut off at the selection like the saved file
        let mut marks = div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(w))
            .h(px(h))
            .overflow_hidden();
        if let Some(edit) = &self.edit {
            for mark in edit.marks.iter().chain(&edit.live) {
                marks = marks.child(self.layer(mark, view, (x, y)));
            }
        }

        let (_, _, pw, ph) = self.pixel_rect(view, (x, y, w, h));
        // above the selection, or inside it when it touches the top edge
        let label_y = if y >= 26. { y - 26. } else { y + 4. };
        let mut root = root
            .child(marks)
            .child(dim(0., 0., vw, y))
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
            );

        if let Some(edit) = &self.edit {
            // below the selection, else above it, else at the bottom of the screen
            let top = if y + h + 84. < vh {
                y + h + 12.
            } else if y >= 96. {
                y - 84.
            } else {
                vh - 84.
            };
            let hint = "b h l a r f o n x tools · 1-6 color · [ ] size · u/U undo/redo · \
                        Enter done · Ctrl+C copy · Ctrl+S save · Esc cancel";
            root = root.child(
                centered(top, vw)
                    .child(self.toolbar(edit, cx))
                    .child(div().text_size(px(10.)).text_color(rgb(SOFT)).child(hint)),
            );
        }
        root
    }
}
