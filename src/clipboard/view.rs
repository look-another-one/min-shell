use super::{
    clip,
    store::{self, Item},
};
use gpui::{layer_shell::*, prelude::*, *};

const BG: u32 = 0x1b1f21;
const WELL: u32 = 0x15191b;
const LINE: u32 = 0x3a4043;
const TEXT: u32 = 0xe8eaea;
const MUTED: u32 = 0x8c9496;
const SEL: u32 = 0x28362a;
const ACCENT: u32 = 0xb5e08a;
const PREVIEW_LIMIT: usize = 20_000;

#[derive(Clone, Copy, PartialEq)]
enum Confirm {
    None,
    Delete(i64),
    Clear,
}

pub struct History {
    items: Vec<Item>,
    query: String,
    filter: usize,
    selected: usize,
    confirm: Confirm,
    searching: bool,
    scroll: ScrollHandle,
    preview_scroll: ScrollHandle,
    focus: FocusHandle,
}

fn title(i: &Item) -> String {
    if i.is_image() {
        return "Image".into();
    }
    i.body
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("(blank)")
        .chars()
        .take(23)
        .collect()
}

fn age(t: i64) -> String {
    match (store::now() - t).max(0) {
        0..60 => "Just now".into(),
        s @ 60..3600 => format!("{} min", s / 60),
        s @ 3600..86400 => format!("{} h", s / 3600),
        s => format!("{} d", s / 86400),
    }
}

impl History {
    fn visible(&self) -> Vec<&Item> {
        let q = self.query.to_lowercase();
        self.items
            .iter()
            .filter(|i| match self.filter {
                1 => !i.is_image(),
                2 => i.is_image(),
                _ => true,
            })
            .filter(|i| q.is_empty() || (!i.is_image() && i.body.to_lowercase().contains(&q)))
            .collect()
    }

    fn copy(&self, window: &mut Window) {
        if let Some(item) = self.visible().get(self.selected) {
            match clip::put(item.id) {
                Ok(()) => eprintln!("clipboard: copied item {}", item.id),
                Err(e) => eprintln!("clipboard: copy failed: {e}"),
            }
            window.remove_window();
        }
    }

    fn reset_preview(&self) {
        self.preview_scroll.set_offset(point(px(0.), px(0.)));
    }

    fn clear_now(&mut self) {
        match store::open() {
            Ok(db) => store::clear(&db),
            Err(e) => eprintln!("clipboard: {e}"),
        }
        self.items.clear();
        self.selected = 0;
        self.scroll.scroll_to_item(0);
        self.reset_preview();
    }

    fn delete_now(&mut self, id: i64) {
        match store::open() {
            Ok(db) => store::delete(&db, id),
            Err(e) => eprintln!("clipboard: {e}"),
        }
        self.items.retain(|i| i.id != id);
        let last = self.visible().len().saturating_sub(1);
        self.selected = self.selected.min(last);
        self.scroll.scroll_to_item(self.selected);
        self.reset_preview();
    }

    fn step(&mut self, down: bool) {
        let last = self.visible().len().saturating_sub(1);
        let next = if down {
            (self.selected + 1).min(last)
        } else {
            self.selected.saturating_sub(1)
        };
        if next != self.selected {
            self.selected = next;
            self.scroll.scroll_to_item(self.selected);
            self.reset_preview();
        }
    }

    fn tab(&mut self, by: usize) {
        self.filter = (self.filter + by) % 3;
        self.selected = 0;
        self.scroll.scroll_to_item(0);
        self.reset_preview();
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let ctrl = k.modifiers.control;
        let shift = k.modifiers.shift;
        let key = k.key.to_ascii_lowercase();

        if self.searching {
            match key.as_str() {
                "escape" => {
                    // Focus out: leave search, restore the full list.
                    self.searching = false;
                    self.query.clear();
                    self.selected = 0;
                    self.scroll.scroll_to_item(0);
                    self.reset_preview();
                }
                "enter" => self.copy(window),
                "down" => self.step(true),
                "up" => self.step(false),
                "tab" => self.tab(1),
                "backspace" => {
                    self.query.pop();
                    self.selected = 0;
                    self.scroll.scroll_to_item(0);
                    self.reset_preview();
                }
                "u" if ctrl => {
                    self.query.clear();
                    self.selected = 0;
                    self.scroll.scroll_to_item(0);
                    self.reset_preview();
                }
                _ if !ctrl && !k.modifiers.alt && !k.modifiers.platform => {
                    if let Some(c) = k
                        .key_char
                        .as_ref()
                        .filter(|c| !c.chars().all(char::is_control))
                    {
                        self.query.push_str(c);
                        self.selected = 0;
                        self.scroll.scroll_to_item(0);
                        self.reset_preview();
                    }
                }
                _ => {}
            }
            return cx.notify();
        }

        // A pending confirmation consumes its key, or is cancelled by Esc.
        let pending = std::mem::replace(&mut self.confirm, Confirm::None);
        match (pending, key.as_str()) {
            (Confirm::Delete(id), "d") if !shift => {
                self.delete_now(id);
                return cx.notify();
            }
            (Confirm::Clear, "d") if shift => {
                self.clear_now();
                return cx.notify();
            }
            (_, "escape") if pending != Confirm::None => return cx.notify(),
            _ => {}
        }

        match key.as_str() {
            "escape" => {
                if !self.query.is_empty() {
                    self.query.clear();
                    self.selected = 0;
                    self.scroll.scroll_to_item(0);
                } else {
                    return window.remove_window();
                }
            }
            "enter" => self.copy(window),
            "down" | "j" => self.step(true),
            "up" | "k" => self.step(false),
            "n" if ctrl => self.step(true),
            "p" if ctrl => self.step(false),
            "tab" | "l" => self.tab(1),
            "h" => self.tab(2),
            "f" if !ctrl && !k.modifiers.alt && !k.modifiers.platform => self.searching = true,
            "d" if !ctrl && !k.modifiers.alt && !k.modifiers.platform => {
                if shift {
                    if !self.visible().is_empty() {
                        self.confirm = Confirm::Clear;
                    }
                } else if let Some(item) = self.visible().get(self.selected) {
                    let id = item.id;
                    self.confirm = Confirm::Delete(id);
                }
            }
            "backspace" if !self.query.is_empty() => {
                self.query.pop();
                self.selected = 0;
                self.scroll.scroll_to_item(0);
            }
            _ => {}
        }
        cx.notify();
    }
}

impl Render for History {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = self.visible();

        let tabs = ["All items", "Text", "Images"]
            .into_iter()
            .enumerate()
            .map(|(n, label)| {
                div()
                    .id(("tab", n))
                    .flex_1()
                    .h(px(26.))
                    .flex()
                    .justify_center()
                    .items_center()
                    .when(n == self.filter, |d| {
                        d.bg(rgb(0x262c2e)).border_1().border_color(rgb(LINE))
                    })
                    .child(label)
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.filter = n;
                        s.selected = 0;
                        s.scroll.scroll_to_item(0);
                        s.reset_preview();
                        cx.notify();
                    }))
            });

        let row = |n: usize, item: &Item, cx: &mut Context<Self>| {
            let on = n == self.selected;
            let icon = div()
                .size(px(30.))
                .flex_none()
                .overflow_hidden()
                .bg(rgb(0x262c2e))
                .flex()
                .justify_center()
                .items_center();
            let icon = if item.is_image() {
                icon.child(
                    img(store::image_path(&item.body))
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                )
            } else {
                icon.text_color(rgb(if on { ACCENT } else { MUTED }))
                    .child("≡")
            };
            div()
                .id(("row", n))
                .h(px(48.))
                .mb(px(2.))
                .px(px(9.))
                .flex()
                .items_center()
                .gap(px(9.))
                .border_1()
                .border_color(rgba(0))
                .when(on, |d| d.bg(rgb(SEL)).border_color(rgb(0x55704f)))
                .child(icon)
                .child(
                    div()
                        .flex_1()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(title(item))
                        .child(div().text_size(px(11.)).text_color(rgb(MUTED)).child(
                            if item.is_image() {
                                item.mime
                                    .strip_prefix("image/")
                                    .unwrap_or(&item.mime)
                                    .to_uppercase()
                            } else {
                                "Plain text".into()
                            },
                        )),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(if on { ACCENT } else { MUTED }))
                        .child(age(item.time)),
                )
                .on_click(cx.listener(move |s, e: &ClickEvent, window, cx| {
                    if s.selected != n {
                        s.selected = n;
                        s.scroll.scroll_to_item(n);
                        s.reset_preview();
                    }
                    if e.click_count() > 1 {
                        s.copy(window)
                    }
                    cx.notify();
                }))
        };

        let left = div()
            .w(px(306.))
            .h_full()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(rgb(LINE))
            .child(
                div()
                    .h(px(68.))
                    .p(px(15.))
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(
                        div()
                            .h(px(38.))
                            .px(px(12.))
                            .flex()
                            .items_center()
                            .bg(rgb(WELL))
                            .border_1()
                            .border_color(rgb(if self.searching { ACCENT } else { LINE }))
                            .when(self.query.is_empty() && !self.searching, |d| {
                                d.text_color(rgb(MUTED)).child("Press f to search")
                            })
                            .when(!self.query.is_empty() || self.searching, |d| {
                                d.child(format!(
                                    "{}{}",
                                    self.query,
                                    if self.searching { "▏" } else { "" }
                                ))
                            }),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .p(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(div().flex().p(px(3.)).bg(rgb(WELL)).children(tabs))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .px(px(4.))
                            .text_size(px(11.))
                            .text_color(rgb(MUTED))
                            .child("RECENT")
                            .child(
                                div()
                                    .flex()
                                    .gap(px(10.))
                                    .child(format!("{} items", list.len()))
                                    .child(
                                        div()
                                            .id("clear")
                                            .cursor_pointer()
                                            .text_color(rgb(if self.confirm == Confirm::Clear {
                                                0xf08080
                                            } else {
                                                ACCENT
                                            }))
                                            .child(if self.confirm == Confirm::Clear {
                                                "Confirm clear?"
                                            } else {
                                                "Clear history"
                                            })
                                            .on_click(cx.listener(|s, _, _, cx| {
                                                if s.confirm == Confirm::Clear {
                                                    s.clear_now();
                                                } else if !s.visible().is_empty() {
                                                    s.confirm = Confirm::Clear;
                                                }
                                                cx.notify()
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("list")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .flex()
                            .flex_col()
                            .children(list.iter().enumerate().map(|(n, item)| row(n, item, cx))),
                    ),
            );

        let right = div()
            .flex_1()
            .h_full()
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .overflow_hidden();
        let well = div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(rgb(WELL))
            .border_1()
            .border_color(rgb(LINE))
            .p(px(16.));
        let right = match list.get(self.selected) {
            Some(item) => {
                let (body, info) = if item.is_image() {
                    let path = store::image_path(&item.body);
                    let kb = std::fs::metadata(&path).map_or(0, |m| m.len() / 1024);
                    (
                        well.overflow_hidden()
                            .child(img(path).size_full().object_fit(ObjectFit::Contain))
                            .into_any_element(),
                        format!("{} · {kb} KB", item.mime),
                    )
                } else {
                    let total = item.body.chars().count();
                    let shown: String = item.body.chars().take(PREVIEW_LIMIT).collect();
                    let info = if total > PREVIEW_LIMIT {
                        format!("Plain text · {total} characters (showing first {PREVIEW_LIMIT})")
                    } else {
                        format!("Plain text · {total} characters")
                    };
                    (
                        well.id("preview")
                            .overflow_y_scroll()
                            .track_scroll(&self.preview_scroll)
                            .child(shown)
                            .into_any_element(),
                        info,
                    )
                };
                right
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(FontWeight::BOLD)
                            .child(title(item)),
                    )
                    .child(body)
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_size(px(11.))
                            .text_color(rgb(MUTED))
                            .child(info)
                            .child(format!("Copied {}", age(item.time).to_lowercase())),
                    )
            }
            None => right
                .justify_center()
                .items_center()
                .child("Nothing to preview")
                .child(
                    div()
                        .text_color(rgb(MUTED))
                        .child("Copy text or an image to start"),
                ),
        };

        let alert = match self.confirm {
            Confirm::None => None,
            Confirm::Delete(_) => {
                Some("Delete this item? Press d again to delete, Esc to cancel".to_string())
            }
            Confirm::Clear => {
                Some("Clear all history? Press Shift+D again to confirm, Esc to cancel".to_string())
            }
        };
        let alert = alert.map(|msg| {
            div()
                .flex_none()
                .flex()
                .items_center()
                .justify_between()
                .px(px(12.))
                .py(px(7.))
                .bg(rgb(0x33291d))
                .border_b_1()
                .border_color(rgb(0x5a4a2e))
                .text_size(px(11.))
                .text_color(rgb(0xf2d08a))
                .child(msg)
        });

        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(BG))
            .border_1()
            .border_color(rgb(LINE))
            .font_family("JetBrainsMono Nerd Font")
            .text_size(px(13.))
            .text_color(rgb(TEXT))
            .children(alert)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(left)
                    .child(right),
            )
    }
}

pub fn open_window(cx: &mut App) -> Task<Result<WindowHandle<History>>> {
    let items = store::open()
        .map_err(|e| e.to_string())
        .and_then(|db| store::all(&db).map_err(|e| e.to_string()))
        .unwrap_or_else(|e| {
            eprintln!("clipboard: {e}");
            Vec::new()
        });
    let options = WindowOptions {
        titlebar: None,
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(0.), px(0.)),
            size(px(880.), px(620.)),
        ))),
        window_background: WindowBackgroundAppearance::Transparent,
        // no anchor = centred
        kind: WindowKind::LayerShell(LayerShellOptions {
            namespace: "clipman".into(),
            layer: Layer::Overlay,
            keyboard_interactivity: KeyboardInteractivity::Exclusive,
            ..Default::default()
        }),
        ..Default::default()
    };
    cx.open_window(options, |window, cx| {
        cx.new(|cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            History {
                items,
                query: String::new(),
                filter: 0,
                selected: 0,
                confirm: Confirm::None,
                searching: false,
                scroll: ScrollHandle::new(),
                preview_scroll: ScrollHandle::new(),
                focus,
            }
        })
    })
}
