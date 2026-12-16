mod notify;
mod view;

use futures::{StreamExt, channel::mpsc};
use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
use gpui::{prelude::*, *};
use std::{path::PathBuf, time::Duration};
use view::Toasts;

pub type Tx = mpsc::UnboundedSender<Event>;

pub enum Event {
    Notify(Note),
    Close(u32),
    Expire(u32, u64),
}

#[derive(Clone)]
pub struct Note {
    pub id: u32,
    pub seq: u64,
    pub app: String,
    pub summary: String,
    pub body: String,
    pub timeout: Option<Duration>,
    pub icon: Option<PathBuf>,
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

/// Serves org.freedesktop.Notifications and draws toast windows for as long as the app runs.
pub fn start(cx: &mut App) {
    let (tx, mut rx) = mpsc::unbounded();
    // another notification daemon must not take the OSD and clipboard down with it
    let dbus = notify::serve(tx.clone())
        .inspect_err(|e| eprintln!("notifications disabled: {e}"))
        .ok();

    cx.spawn(async move |cx| {
        let _dbus = dbus; // keeps the D-Bus name alive
        let mut toasts: Option<WindowHandle<Toasts>> = None;
        let mut notes: Vec<Note> = Vec::new();
        let mut seq = 0u64;

        while let Some(event) = rx.next().await {
            match event {
                Event::Notify(mut n) => {
                    seq += 1;
                    n.seq = seq;
                    if let Some(t) = n.timeout {
                        after(cx, tx.clone(), t, Event::Expire(n.id, seq));
                    }
                    notes.retain(|old| old.id != n.id);
                    notes.insert(0, n);
                    notes.truncate(20);
                }
                Event::Close(id) => notes.retain(|n| n.id != id),
                Event::Expire(id, s) => notes.retain(|n| !(n.id == id && n.seq == s)),
            }

            // Reopening is simpler and more reliable than resizing a layer surface.
            if let Some(w) = toasts.take() {
                let _ = cx.update(|cx| w.update(cx, |_, win, _| win.remove_window()));
            }
            let shown: Vec<Note> = notes.iter().take(view::MAX).cloned().collect();
            if !shown.is_empty() {
                let h = shown.len() as f32 * (view::TOAST_H + view::GAP) - view::GAP;
                let tx = tx.clone();
                toasts = cx
                    .open_window(
                        options(Anchor::TOP | Anchor::RIGHT, view::TOAST_W, h),
                        |_, cx| cx.new(|_| Toasts { notes: shown, tx }),
                    )
                    .await
                    .ok();
            }
        }
    })
    .detach();
}
