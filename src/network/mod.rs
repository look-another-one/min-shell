mod nm;
pub(crate) mod view;

use gpui::{
    App, AppContext, Bounds, Result, Task, WindowBackgroundAppearance, WindowBounds, WindowHandle,
    WindowKind, WindowOptions,
    layer_shell::{KeyboardInteractivity, Layer, LayerShellOptions},
    point, px, size,
};

pub fn open(cx: &mut App) -> Task<Result<WindowHandle<view::NetMan>>> {
    let options = WindowOptions {
        titlebar: None,
        app_id: Some("netman".into()),
        window_background: WindowBackgroundAppearance::Transparent,
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(880.), px(620.)),
        })),
        // no anchor = centred
        kind: WindowKind::LayerShell(LayerShellOptions {
            namespace: "netman".into(),
            layer: Layer::Overlay,
            keyboard_interactivity: KeyboardInteractivity::Exclusive,
            ..Default::default()
        }),
        ..Default::default()
    };
    cx.open_window(options, |window, cx| {
        cx.new(|cx| view::NetMan::new(window, cx))
    })
}
