mod notify;
mod watch;

use futures::{StreamExt, channel::mpsc};
use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
use gpui::{prelude::*, *};
use std::time::Duration;

pub type Tx = mpsc::UnboundedSender<Event>;

pub enum Event {
    Osd { label: String, value: Option<f32> },
    HideOsd(u64),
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
}

const W: f32 = 320.;
const CARD_H: f32 = 84.;
const GAP: f32 = 8.;
const MAX: usize = 4;

fn card() -> Div {
    div()
        .flex()
        .flex_col()
        .justify_center()
        .gap_1()
        .px_4()
        .overflow_hidden()
        .rounded_lg()
        .border_1()
        .border_color(rgb(0x313244))
        .bg(rgb(0x1e1e2e))
        .text_color(rgb(0xcdd6f4))
        .font_family("JetBrains Mono")
        .text_size(px(13.))
}

struct Osd {
    label: String,
    value: Option<f32>,
}

impl Render for Osd {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        card().size_full().child(self.label.clone()).children(self.value.map(|v| {
            div().w_full().h(px(6.)).rounded_full().bg(rgb(0x313244)).child(
                div().h_full().rounded_full().bg(rgb(0x89b4fa)).w(relative(v.clamp(0., 1.))),
            )
        }))
    }
}

struct Toasts {
    notes: Vec<Note>,
    tx: Tx,
}

impl Render for Toasts {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let tx = self.tx.clone();
        div().size_full().flex().flex_col().gap(px(GAP)).children(
            self.notes.iter().map(move |n| {
                let (tx, id) = (tx.clone(), n.id);
                card()
                    .h(px(CARD_H))
                    .flex_shrink_0()
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .truncate()
                            .child(format!("{} · {}", n.app, n.summary)),
                    )
                    .child(div().line_clamp(2).child(n.body.clone()))
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        let _ = tx.unbounded_send(Event::Close(id));
                    })
            }),
        )
    }
}

fn options(anchor: Anchor, height: f32) -> WindowOptions {
    WindowOptions {
        titlebar: None,
        focus: false,
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(W), px(height)),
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

/// Watches the system and serves notifications for as long as the app runs.
pub fn start(cx: &mut App) {
    let (tx, mut rx) = mpsc::unbounded();
    watch::spawn(tx.clone());
    // another notification daemon must not take the OSD and clipboard down with it
    let dbus = notify::serve(tx.clone())
        .inspect_err(|e| eprintln!("notifications disabled: {e}"))
        .ok();

    cx.spawn(async move |cx| {
        let _dbus = dbus; // keeps the D-Bus name alive
        let mut osd: Option<WindowHandle<Osd>> = None;
        let mut toasts: Option<WindowHandle<Toasts>> = None;
        let mut notes: Vec<Note> = Vec::new();
        let (mut generation, mut seq) = (0u64, 0u64);

        while let Some(event) = rx.next().await {
            let mut redraw = false;
            match event {
                Event::Osd { label, value } => {
                    generation += 1;
                    let updated = cx.update(|cx| {
                        osd.is_some_and(|w| {
                            w.update(cx, |v, _, cx| {
                                v.label = label.clone();
                                v.value = value;
                                cx.notify();
                            })
                            .is_ok()
                        })
                    });
                    if !updated {
                        osd = cx
                            .open_window(options(Anchor::BOTTOM, 64.), move |_, cx| {
                                cx.new(|_| Osd { label, value })
                            })
                            .await
                            .ok();
                    }
                    after(cx, tx.clone(), Duration::from_millis(1500), Event::HideOsd(generation));
                }
                Event::HideOsd(g) if g == generation => {
                    if let Some(w) = osd.take() {
                        let _ = cx.update(|cx| w.update(cx, |_, win, _| win.remove_window()));
                    }
                }
                Event::HideOsd(_) => {}
                Event::Notify(mut n) => {
                    seq += 1;
                    n.seq = seq;
                    if let Some(t) = n.timeout {
                        after(cx, tx.clone(), t, Event::Expire(n.id, seq));
                    }
                    notes.retain(|old| old.id != n.id);
                    notes.insert(0, n);
                    notes.truncate(20);
                    redraw = true;
                }
                Event::Close(id) => {
                    notes.retain(|n| n.id != id);
                    redraw = true;
                }
                Event::Expire(id, s) => {
                    notes.retain(|n| !(n.id == id && n.seq == s));
                    redraw = true;
                }
            }

            // Reopening is simpler and more reliable than resizing a layer surface.
            if redraw {
                if let Some(w) = toasts.take() {
                    let _ = cx.update(|cx| w.update(cx, |_, win, _| win.remove_window()));
                }
                let shown: Vec<Note> = notes.iter().take(MAX).cloned().collect();
                if !shown.is_empty() {
                    let h = shown.len() as f32 * (CARD_H + GAP) - GAP;
                    let tx = tx.clone();
                    toasts = cx
                        .open_window(options(Anchor::TOP | Anchor::RIGHT, h), |_, cx| {
                            cx.new(|_| Toasts { notes: shown, tx })
                        })
                        .await
                        .ok();
                }
            }
        }
    })
    .detach();
}
