use gpui::{
    App, Bounds, Context, FocusHandle, FontWeight, KeyDownEvent, Result, Size, Task, Window,
    WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions, div,
    layer_shell::*, point, prelude::*, px, relative, rgb,
};

pub struct ScreenTime {
    week: bool,
    rows: Vec<(String, i64)>,
    focus: FocusHandle,
}

fn load(week: bool) -> Vec<(String, i64)> {
    super::totals(if week { 7 } else { 1 }).unwrap_or_else(|e| {
        eprintln!("screentime: {e}");
        Vec::new()
    })
}

fn duration(secs: i64) -> String {
    match (secs / 3600, secs % 3600 / 60) {
        (0, 0) => "<1m".into(),
        (0, m) => format!("{m}m"),
        (h, m) => format!("{h}h {m:02}m"),
    }
}

impl ScreenTime {
    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev.keystroke.key.as_str() {
            "escape" | "q" => return window.remove_window(),
            "tab" | "h" | "l" | "left" | "right" => {
                self.week = !self.week;
                self.rows = load(self.week);
            }
            _ => return,
        }
        cx.notify();
    }
}

impl Render for ScreenTime {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let total: i64 = self.rows.iter().map(|r| r.1).sum();
        let max = self.rows.first().map_or(1, |r| r.1.max(1));
        let title = if self.week { "LAST 7 DAYS" } else { "TODAY" };

        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(16.))
            .font_family("JetBrainsMono Nerd Font")
            .text_size(px(12.))
            .text_color(rgb(0xdde4e3))
            .bg(rgb(0x191d20))
            .border_1()
            .border_color(rgb(0x3a4448))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .font_weight(FontWeight::BOLD)
                    .child(title)
                    .child(duration(total)),
            )
            .child(
                div()
                    .id("apps")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(self.rows.iter().map(|(app, secs)| {
                        div()
                            .pb(px(10.))
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .flex()
                                    .justify_between()
                                    .gap(px(8.))
                                    .child(div().min_w_0().truncate().child(app.clone()))
                                    .child(duration(*secs)),
                            )
                            .child(
                                div().h(px(4.)).bg(rgb(0x252c30)).child(
                                    div()
                                        .h_full()
                                        .w(relative(*secs as f32 / max as f32))
                                        .bg(rgb(0xa7d98c)),
                                ),
                            )
                    })),
            )
            .child(
                div()
                    .text_color(rgb(0x8e9da2))
                    .child("Tab: today / 7 days   Esc: close"),
            )
    }
}

pub fn open(cx: &mut App) -> Task<Result<WindowHandle<ScreenTime>>> {
    let options = WindowOptions {
        titlebar: None,
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: point(px(0.), px(0.)),
            size: Size::new(px(380.), px(480.)),
        })),
        app_id: Some("screentime".into()),
        window_background: WindowBackgroundAppearance::Opaque,
        // no anchor = centred on screen
        kind: WindowKind::LayerShell(LayerShellOptions {
            namespace: "screentime".into(),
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
            ScreenTime {
                week: false,
                rows: load(false),
                focus,
            }
        })
    })
}
