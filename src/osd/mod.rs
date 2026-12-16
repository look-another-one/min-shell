mod view;
mod watch;

use futures::{StreamExt, channel::mpsc};
use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
use gpui::{prelude::*, *};
use std::time::Duration;
use view::{Osd, OsdView};

pub type Tx = mpsc::UnboundedSender<Event>;

pub enum Event {
    Osd(Osd),
    HideOsd(u64),
}

fn options(anchor: Anchor, width: f32, height: f32) -> WindowOptions {
    WindowOptions {
        titlebar: None,
        focus: false,
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(width), px(height)),
        })),
        window_background: WindowBackgroundAppearance::Transparent,
        kind: WindowKind::LayerShell(LayerShellOptions {
            namespace: "osdd".into(),
            layer: Layer::Overlay,
            anchor,
            margin: Some((px(12.), px(12.), px(60.), px(12.))),
            keyboard_interactivity: KeyboardInteractivity::None,
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn after(cx: &mut AsyncApp, tx: Tx, delay: Duration, event: Event) {
    cx.spawn(async move |cx| {
        cx.background_executor().timer(delay).await;
        let _ = tx.unbounded_send(event);
    })
    .detach();
}

/// Watches the system and shows OSD windows for as long as the app runs.
pub fn start(cx: &mut App) {
    let (tx, mut rx) = mpsc::unbounded();
    watch::spawn(tx.clone());

    cx.spawn(async move |cx| {
        let mut osd: Option<(bool, WindowHandle<OsdView>)> = None;
        let mut generation = 0u64;

        while let Some(event) = rx.next().await {
            match event {
                Event::Osd(data) => {
                    generation += 1;
                    let compact = data.compact();
                    // same shape: update in place; otherwise the window size must change
                    let updated = cx.update(|cx| {
                        osd.is_some_and(|(c, w)| {
                            c == compact
                                && w.update(cx, |v, _, cx| {
                                    v.osd = data.clone();
                                    cx.notify();
                                })
                                .is_ok()
                        })
                    });
                    if !updated {
                        if let Some((_, w)) = osd.take() {
                            let _ = cx.update(|cx| w.update(cx, |_, win, _| win.remove_window()));
                        }
                        let (w, h) = data.size();
                        osd = cx
                            .open_window(options(Anchor::BOTTOM, w, h), move |_, cx| {
                                cx.new(|_| OsdView { osd: data })
                            })
                            .await
                            .ok()
                            .map(|w| (compact, w));
                    }
                    after(
                        cx,
                        tx.clone(),
                        Duration::from_millis(1500),
                        Event::HideOsd(generation),
                    );
                }
                Event::HideOsd(g) if g == generation => {
                    if let Some((_, w)) = osd.take() {
                        let _ = cx.update(|cx| w.update(cx, |_, win, _| win.remove_window()));
                    }
                }
                Event::HideOsd(_) => {}
            }
        }
    })
    .detach();
}
