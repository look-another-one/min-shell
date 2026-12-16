mod nm;
mod ui;

use gpui::{
    App, AppContext, Bounds, TaskExt, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions,
    layer_shell::{KeyboardInteractivity, LayerShellOptions},
    point, px, size,
};

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        let options = WindowOptions {
            titlebar: None,
            app_id: Some("netman".into()),
            window_background: WindowBackgroundAppearance::Transparent,
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(0.), px(0.)),
                size: size(px(728.), px(502.)),
            })),
            // no anchor = centred on the focused output
            kind: WindowKind::LayerShell(LayerShellOptions {
                namespace: "netman".into(),
                keyboard_interactivity: KeyboardInteractivity::Exclusive,
                ..Default::default()
            }),
            ..Default::default()
        };
        cx.open_window(options, |window, cx| cx.new(|cx| ui::NetMan::new(window, cx)))
            .detach_and_log_err(cx);
    });
}
