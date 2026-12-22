//! Region screenshot: freeze every output, drag to select, annotate, then save, copy and notify.
//! Runs inside the daemon, which owns the windows.

mod annotate;
mod capture;
mod save;
mod view;

use gpui::{
    AnyWindowHandle, App, AppContext, AsyncApp, Bounds, DisplayId, Window,
    WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, layer_shell::*, point, px,
    size,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use uuid::Uuid;

/// The overlay windows of one screenshot, so any of them can close all.
#[derive(Default)]
struct Session {
    windows: RefCell<Vec<AnyWindowHandle>>,
    /// The overlay holding the selection, once there is one. The compositor decides which
    /// output gets the keyboard, so the others hand their keys to this one.
    editor: Cell<Option<AnyWindowHandle>>,
    /// Set by `close`: a window that was busy forwarding a key must remove itself.
    done: Cell<bool>,
}

impl Session {
    fn close(&self, window: &mut Window, cx: &mut App) {
        self.done.set(true);
        let this = window.window_handle();
        for w in self.windows.borrow().iter().copied().filter(|w| *w != this) {
            let _ = w.update(cx, |_, window, _| window.remove_window());
        }
        window.remove_window();
    }
}

fn options(display: DisplayId) -> WindowOptions {
    WindowOptions {
        titlebar: None,
        display_id: Some(display),
        // size 0 with every edge anchored: the compositor stretches it over the output
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(0.), px(0.)),
        })),
        window_background: WindowBackgroundAppearance::Opaque,
        kind: WindowKind::LayerShell(LayerShellOptions {
            namespace: "screenshot".into(),
            layer: Layer::Overlay,
            anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
            // -1: cover the bar instead of sitting beside it
            exclusive_zone: Some(px(-1.)),
            keyboard_interactivity: KeyboardInteractivity::Exclusive,
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// Captures every output, then covers each with its frozen image.
pub async fn open(cx: &mut AsyncApp) -> Result<Vec<AnyWindowHandle>, String> {
    let frames = cx
        .background_spawn(async { capture::all() })
        .await
        .map_err(|e| e.to_string())
        .inspect_err(|e| save::failed(e))?;

    // GPUI identifies an output by a UUID derived from its name (like the bar)
    let displays: Vec<(Uuid, DisplayId)> = cx.update(|cx| {
        cx.displays()
            .iter()
            .filter_map(|d| Some((d.uuid().ok()?, d.id())))
            .collect()
    });

    let session = Rc::new(Session::default());
    let mut windows: Vec<AnyWindowHandle> = Vec::new();
    for frame in frames {
        let uuid = Uuid::new_v5(&Uuid::NAMESPACE_DNS, frame.output.as_bytes());
        let Some(&(_, id)) = displays.iter().find(|d| d.0 == uuid) else {
            continue;
        };
        let output = frame.output.clone();
        let session = session.clone();
        let opened = cx
            .open_window(options(id), move |window, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    window.focus(&focus, cx);
                    view::Overlay::new(frame, focus, session)
                })
            })
            .await;
        match opened {
            Ok(w) => windows.push(w.into()),
            Err(e) => eprintln!("cannot open screenshot on {output}: {e}"),
        }
    }
    if windows.is_empty() {
        return Err("no output could be shown".into());
    }
    *session.windows.borrow_mut() = windows.clone();
    Ok(windows)
}
