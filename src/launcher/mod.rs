mod apps;
mod calc;
mod view;

pub use apps::find_icon;

use gpui::{
    App, Bounds, Context, FocusHandle, ImgResourceLoader, KeyDownEvent, Resource, Result,
    ScrollStrategy, Size, Task, UniformListScrollHandle, Window, WindowBackgroundAppearance,
    WindowBounds, WindowHandle, WindowKind, WindowOptions, layer_shell::*, point, prelude::*, px,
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
            size: Size::new(px(380.), px(540.)),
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
