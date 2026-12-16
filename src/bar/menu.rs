//! A tray item's menu: a transparent surface under the bar with a panel on it.
//! Clicking anywhere outside the panel, or Escape, closes it.

use super::tray::{self, Entry};
use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
use gpui::{prelude::*, *};

const WIDTH: f32 = 240.;

pub struct Menu {
    service: String,
    path: String,
    entries: Vec<Entry>,
    right: Pixels,
    focus: FocusHandle,
}

impl Menu {
    fn row(&self, ix: usize, entry: &Entry) -> AnyElement {
        if entry.separator {
            return div()
                .h(px(1.))
                .my(px(4.))
                .flex_none()
                .bg(rgb(0x333e42))
                .into_any_element();
        }
        let clickable = entry.enabled && !entry.submenu;
        let (service, path, id) = (self.service.clone(), self.path.clone(), entry.id);
        div()
            .id(ix)
            .h(px(26.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .pr(px(10.))
            .pl(px(10. + 12. * entry.depth as f32))
            .text_color(rgb(if clickable { 0xeaf1ed } else { 0x8c9da1 }))
            .child(
                div()
                    .w(px(10.))
                    .flex_none()
                    .text_color(rgb(0xc4f494))
                    .child(if entry.checked { "✓" } else { "" }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(entry.label.clone()),
            )
            .when(clickable, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(rgb(0x2a382d)))
                    .on_click(move |_, window, _| {
                        let (service, path) = (service.clone(), path.clone());
                        std::thread::spawn(move || {
                            if let Err(e) = tray::click(&service, &path, id) {
                                eprintln!("tray menu: {e}");
                            }
                        });
                        window.remove_window();
                    })
            })
            .into_any_element()
    }
}

impl Render for Menu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows: Vec<AnyElement> = self
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| self.row(i, e))
            .collect();
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|_, e: &KeyDownEvent, window, _| {
                if e.keystroke.key == "escape" {
                    window.remove_window();
                }
            }))
            .size_full()
            .relative()
            .on_mouse_down(MouseButton::Left, |_, window, _| window.remove_window())
            .on_mouse_down(MouseButton::Right, |_, window, _| window.remove_window())
            .child(
                div()
                    .id("menu")
                    .absolute()
                    .top(px(4.))
                    .right(self.right)
                    .w(px(WIDTH))
                    .max_h(relative(0.9))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .py(px(4.))
                    .bg(rgb(0x171c1e))
                    .border_1()
                    .border_color(rgb(0x333e42))
                    .font_family("JetBrains Mono")
                    .text_size(px(12.))
                    // keep clicks on the panel from reaching the closing handler
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .children(rows),
            )
    }
}

/// Opens the menu with its panel centred on `x`, a position along the bar.
pub fn open(
    display: DisplayId,
    (service, path): (String, String),
    entries: Vec<Entry>,
    x: Pixels,
    bar_width: Pixels,
    cx: &mut App,
) -> Task<Result<WindowHandle<Menu>>> {
    let right = (bar_width - x - px(WIDTH / 2.)).max(px(8.));
    let options = WindowOptions {
        titlebar: None,
        display_id: Some(display),
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(0.), px(0.)),
        })),
        window_background: WindowBackgroundAppearance::Transparent,
        kind: WindowKind::LayerShell(LayerShellOptions {
            namespace: "traymenu".into(),
            layer: Layer::Overlay,
            // all four edges: fills the screen below the bar
            anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
            keyboard_interactivity: KeyboardInteractivity::Exclusive,
            ..Default::default()
        }),
        ..Default::default()
    };
    cx.open_window(options, move |window, cx| {
        cx.new(|cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            Menu {
                service,
                path,
                entries,
                right,
                focus,
            }
        })
    })
}
