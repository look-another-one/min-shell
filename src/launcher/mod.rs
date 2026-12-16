mod apps;
mod calc;

pub use apps::find_icon;

use gpui::{
    App, Bounds, Context, FocusHandle, FontWeight, ImgResourceLoader, KeyDownEvent, MouseButton,
    Resource, ScrollStrategy,
    Size, Task, UniformListScrollHandle, Window, WindowHandle, Result, WindowBackgroundAppearance, WindowBounds, WindowKind,
    WindowOptions, div, img, layer_shell::*, point, prelude::*, px, rgb, uniform_list,
};
use std::sync::Arc;

pub struct Launcher {
    apps: Arc<Vec<apps::App>>,
    hits: Vec<usize>,
    query: String,
    selected: usize,
    calc: Option<String>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
}

impl Launcher {
    /// The calculator result, if any, takes the first row.
    fn rows(&self) -> usize {
        self.hits.len() + self.calc.is_some() as usize
    }

    fn select(&mut self, ix: usize) {
        self.selected = ix;
        self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
    }

    fn run(&mut self, ix: usize, window: &mut Window, _: &mut Context<Self>) {
        let ix = match &self.calc {
            Some(result) if ix == 0 => {
                return match apps::copy(result) {
                    Ok(()) => window.remove_window(),
                    Err(e) => eprintln!("wl-copy: {e}"),
                };
            }
            Some(_) => ix - 1,
            None => ix,
        };
        let Some(&i) = self.hits.get(ix) else { return };
        match apps::launch(&self.apps[i]) {
            Ok(()) => window.remove_window(),
            Err(e) => eprintln!("launch {}: {e}", self.apps[i].name),
        }
    }

    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        let last = self.rows().saturating_sub(1);
        match k.key.as_str() {
            "escape" => return window.remove_window(),
            "enter" => return self.run(self.selected, window, cx),
            "up" => self.select(self.selected.saturating_sub(1)),
            "down" => self.select((self.selected + 1).min(last)),
            key => {
                if key == "backspace" {
                    if k.modifiers.control {
                        self.query.clear();
                    } else {
                        self.query.pop();
                    }
                } else if k.modifiers.control || k.modifiers.alt || k.modifiers.platform {
                    return;
                } else if let Some(c) = &k.key_char {
                    self.query.extend(c.chars().filter(|c| !c.is_control()));
                } else {
                    return;
                }
                self.hits = apps::search(&self.apps, &self.query);
                self.calc = calc::eval(&self.query);
                self.select(0);
            }
        }
        cx.notify();
    }

    fn row(&self, ix: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let is_calc = ix == 0 && self.calc.is_some();
        let (title, subtitle, icon) = match &self.calc {
            Some(result) if is_calc => (result.clone(), "Enter to copy".to_string(), None),
            _ => {
                let app = &self.apps[self.hits[ix - self.calc.is_some() as usize]];
                (app.name.clone(), app.subtitle.clone(), app.icon.clone())
            }
        };
        let on = ix == self.selected;
        div().h(px(51.)).pb(px(3.)).child(
            div()
                .id(ix)
                .h(px(48.))
                .flex()
                .items_center()
                .gap(px(9.))
                .px(px(9.))
                .rounded(px(7.))
                .border_1()
                .border_color(if on { rgb(0x536a52) } else { rgb(0x191d20) })
                .when(on, |d| d.bg(rgb(0x29382c)))
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| this.run(ix, window, cx)),
                )
                .child(
                    div()
                        .size(px(30.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(5.))
                        .bg(if on { rgb(0x354638) } else { rgb(0x252c30) })
                        .when(is_calc, |d| d.text_color(rgb(0xa7d98c)).child("="))
                        .children(icon.map(|p| img(p).size(px(22.)))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(if on { rgb(0xf2f5f3) } else { rgb(0xdde4e3) })
                                .child(title),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(10.))
                                .line_height(px(14.))
                                .text_color(rgb(0xa6b2b5))
                                .child(subtitle),
                        ),
                ),
        )
    }
}

impl Render for Launcher {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = self.query.is_empty();
        let count = self.hits.len();
        let rows = self.rows();

        let search = div()
            .h(px(68.))
            .px(px(16.))
            .flex()
            .items_center()
            .border_b_1()
            .border_color(rgb(0x353f43))
            .child(
                div()
                    .flex_1()
                    .h(px(38.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(rgb(0x353f43))
                    .bg(rgb(0x15191b))
                    .text_size(px(13.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(if empty { rgb(0xa6b2b5) } else { rgb(0xf2f5f3) })
                            .child(if empty {
                                "Search applications…".to_string()
                            } else {
                                format!("{}▏", self.query)
                            }),
                    ),
            );

        let heading = div()
            .px(px(4.))
            .flex()
            .justify_between()
            .text_color(rgb(0x8e9da2))
            .line_height(px(16.))
            .child(
                div()
                    .text_size(px(10.))
                    .font_weight(FontWeight::BOLD)
                    .child("APPLICATIONS"),
            )
            .child(div().text_size(px(11.)).child(format!("{count} apps")));

        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .font_family("JetBrainsMono Nerd Font")
            .bg(rgb(0x191d20))
            .border_1()
            .border_color(rgb(0x3a4448))
            .rounded(px(16.))
            .child(search)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .px(px(12.))
                    .py(px(14.))
                    .child(heading)
                    .child(
                        uniform_list(
                            "apps",
                            rows,
                            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                                range.map(|ix| this.row(ix, cx)).collect::<Vec<_>>()
                            }),
                        )
                        .track_scroll(&self.scroll)
                        .flex_1(),
                    ),
            )
    }
}

pub fn load() -> Vec<apps::App> {
    apps::load()
}

/// Decodes every icon in the background now, not when its row first appears.
pub fn preload_icons(apps: &[apps::App], cx: &mut App) {
    for icon in apps.iter().filter_map(|a| a.icon.clone()) {
        cx.fetch_asset::<ImgResourceLoader>(&Resource::from(icon));
    }
}

pub fn open(apps: Arc<Vec<apps::App>>, cx: &mut App) -> Task<Result<WindowHandle<Launcher>>> {
    let options = WindowOptions {
        titlebar: None,
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: point(px(0.), px(0.)),
            size: Size::new(px(306.), px(430.)),
        })),
        app_id: Some("launcher".into()),
        window_background: WindowBackgroundAppearance::Transparent,
        // no anchor = centred on screen
        kind: WindowKind::LayerShell(LayerShellOptions {
            namespace: "launcher".into(),
            layer: Layer::Overlay,
            keyboard_interactivity: KeyboardInteractivity::Exclusive,
            anchor: Anchor::empty(),
            ..Default::default()
        }),
        ..Default::default()
    };
    cx.open_window(options, |window, cx| {
        cx.new(|cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            Launcher {
                hits: apps::search(&apps, ""),
                apps,
                query: String::new(),
                selected: 0,
                calc: None,
                focus,
                scroll: UniformListScrollHandle::new(),
            }
        })
    })
}
