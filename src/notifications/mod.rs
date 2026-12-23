//! Notifications: serves `org.freedesktop.Notifications` and draws the toasts.
//!
//! `Stack` holds what is on screen and decides everything: what is visible, when a toast
//! runs out, what to tell the apps. The event loop only feeds it and draws the result.

mod notify;
mod text;
mod view;

use futures::{StreamExt, channel::mpsc};
use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
use gpui::{prelude::*, *};
use image::RgbaImage;
use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};
use view::Toasts;

pub type Tx = mpsc::UnboundedSender<Event>;

static TX: OnceLock<Tx> = OnceLock::new();

/// Toasts waiting beyond this many are dropped, oldest first.
const CAP: usize = 50;
/// The same notification again within this time is the same notification.
const BURST: Duration = Duration::from_secs(1);
/// Reminds the toasts to say how old they are.
const TICK: Duration = Duration::from_secs(30);
/// Never given out by the service, so toggling Do Not Disturb replaces its own toast.
const DND_ID: u32 = u32::MAX;

pub enum Event {
    Notify(Incoming),
    Close(u32, Reason),
    Expire(u32, u64),
    Hover(u32, bool),
    /// A button, or a click on the toast when it has a default action.
    Action(u32, String),
    Dnd,
    Tick,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Urgency {
    Low,
    Normal,
    Critical,
}

/// The reasons the specification gives for `NotificationClosed`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reason {
    Expired = 1,
    Dismissed = 2,
    Called = 3,
}

/// What an app sent, as the service read it.
pub struct Incoming {
    pub id: u32,
    /// The D-Bus name of the app, which is who gets the signals. Empty for our own toasts.
    pub sender: String,
    pub app: String,
    pub summary: String,
    pub body: String,
    pub actions: Vec<(String, String)>,
    pub urgency: Urgency,
    pub timeout: Option<Duration>,
    pub icon: Option<PathBuf>,
    /// The icon is a picture sent by the app (a screenshot), not a theme icon.
    pub photo: bool,
    /// Raw pixels from the `image-data` hint, BGRA.
    pub image: Option<RgbaImage>,
    pub bypass_dnd: bool,
}

/// How long a toast has left.
#[derive(Clone, Copy)]
pub struct Clock {
    pub total: Duration,
    pub ends: Instant,
    /// Set while the pointer is over the toast.
    pub frozen: Option<Duration>,
}

impl Clock {
    fn left(&self, now: Instant) -> Duration {
        self.frozen
            .unwrap_or_else(|| self.ends.saturating_duration_since(now))
    }

    pub fn fraction(&self, now: Instant) -> f32 {
        (self.left(now).as_secs_f32() / self.total.as_secs_f32().max(0.001)).clamp(0., 1.)
    }
}

/// A notification that is live.
#[derive(Clone)]
pub struct Note {
    pub id: u32,
    /// Changes whenever the timer is armed again, so an old `Expire` can be told apart.
    pub seq: u64,
    pub sender: String,
    pub app: String,
    pub summary: String,
    pub body: String,
    pub actions: Vec<(String, String)>,
    pub urgency: Urgency,
    pub icon: Option<PathBuf>,
    pub photo: bool,
    pub image: Option<Arc<RenderImage>>,
    /// How long it stays, once it is on screen; None stays until dismissed.
    pub timeout: Option<Duration>,
    /// Starts when the toast becomes visible, not when it arrives.
    pub clock: Option<Clock>,
    pub born: Instant,
}

/// A message for an app.
pub struct Signal {
    to: String,
    id: u32,
    what: What,
}

enum What {
    Closed(Reason),
    Action(String),
}

/// What the loop has to do after a change.
#[derive(Default)]
struct Effects {
    /// In the order they must be sent.
    signals: Vec<Signal>,
    /// Expire `id` if it still has `seq` after the delay.
    timers: Vec<(u32, u64, Duration)>,
}

impl Effects {
    fn extend(&mut self, other: Effects) {
        self.signals.extend(other.signals);
        self.timers.extend(other.timers);
    }
}

#[derive(Default)]
struct Stack {
    /// Oldest first, like Noctalia: the first `view::MAX` are on screen, the rest wait.
    notes: Vec<Note>,
    seq: u64,
    dnd: bool,
}

impl Stack {
    fn remove(&mut self, index: usize, reason: Reason, fx: &mut Effects) {
        let n = self.notes.remove(index);
        if !n.sender.is_empty() {
            fx.signals.push(Signal {
                to: n.sender,
                id: n.id,
                what: What::Closed(reason),
            });
        }
    }

    /// Starts the clock of every toast that just became visible.
    fn start_clocks(&mut self, now: Instant, fx: &mut Effects) {
        for n in self.notes.iter_mut().take(view::MAX) {
            let (None, Some(total)) = (n.clock, n.timeout) else {
                continue;
            };
            self.seq += 1;
            n.seq = self.seq;
            n.clock = Some(Clock {
                total,
                ends: now + total,
                frozen: None,
            });
            fx.timers.push((n.id, n.seq, total));
        }
    }

    fn notify(&mut self, inc: Incoming, now: Instant) -> Effects {
        let mut fx = Effects::default();
        let at = self.notes.iter().position(|n| n.id == inc.id);

        let burst = at.is_none()
            && self.notes.iter().any(|n| {
                n.sender == inc.sender
                    && n.app == inc.app
                    && n.summary == inc.summary
                    && n.body == inc.body
                    && now.saturating_duration_since(n.born) < BURST
            });
        if burst {
            return fx;
        }
        if self.dnd && !inc.bypass_dnd && inc.urgency != Urgency::Critical {
            // an update to a toast that is up must not leave the old text behind
            if let Some(i) = at {
                self.remove(i, Reason::Dismissed, &mut fx);
            }
            return fx;
        }

        let note = Note {
            id: inc.id,
            seq: 0,
            sender: inc.sender,
            app: inc.app,
            summary: inc.summary,
            body: inc.body,
            actions: inc.actions,
            urgency: inc.urgency,
            icon: inc.icon,
            photo: inc.photo,
            image: inc
                .image
                .map(|i| Arc::new(RenderImage::new(vec![image::Frame::new(i)]))),
            timeout: inc.timeout,
            clock: None,
            born: now,
        };
        match at {
            // updated in place, like a progress notification expects
            Some(i) => self.notes[i] = note,
            None => self.notes.push(note),
        }
        while self.notes.len() > CAP {
            let i = self
                .notes
                .iter()
                .position(|n| n.urgency != Urgency::Critical)
                .unwrap_or(0);
            self.remove(i, Reason::Expired, &mut fx);
        }
        self.start_clocks(now, &mut fx);
        fx
    }

    fn close(&mut self, id: u32, reason: Reason, now: Instant) -> Effects {
        let mut fx = Effects::default();
        if let Some(i) = self.notes.iter().position(|n| n.id == id) {
            self.remove(i, reason, &mut fx);
            self.start_clocks(now, &mut fx);
        }
        fx
    }

    fn expire(&mut self, id: u32, seq: u64, now: Instant) -> Effects {
        let live = self.notes.iter().any(|n| {
            n.id == id && n.seq == seq && n.clock.is_some_and(|c| c.frozen.is_none())
        });
        if live {
            return self.close(id, Reason::Expired, now);
        }
        Effects::default()
    }

    /// The pointer over a toast keeps it up; leaving gives it the time it had left.
    fn hover(&mut self, id: u32, on: bool, now: Instant) -> Effects {
        let mut fx = Effects::default();
        let Some(n) = self.notes.iter_mut().find(|n| n.id == id) else {
            return fx;
        };
        let Some(clock) = &mut n.clock else {
            return fx;
        };
        match (on, clock.frozen) {
            (true, None) => clock.frozen = Some(clock.left(now)),
            (false, Some(left)) => {
                clock.ends = now + left;
                clock.frozen = None;
                self.seq += 1;
                n.seq = self.seq;
                fx.timers.push((id, n.seq, left));
                return fx;
            }
            _ => return fx,
        }
        // an `Expire` that is already on its way must not close it
        self.seq += 1;
        n.seq = self.seq;
        fx
    }

    fn action(&mut self, id: u32, key: String, now: Instant) -> Effects {
        let mut fx = Effects::default();
        if let Some(n) = self.notes.iter().find(|n| n.id == id)
            && !n.sender.is_empty()
        {
            fx.signals.push(Signal {
                to: n.sender.clone(),
                id,
                what: What::Action(key),
            });
        }
        fx.extend(self.close(id, Reason::Dismissed, now));
        fx
    }

    fn toggle_dnd(&mut self, now: Instant) -> Effects {
        self.dnd = !self.dnd;
        let mut fx = Effects::default();
        if self.dnd {
            // what is on screen goes away; critical ones stay
            let mut i = self.notes.len();
            while i > 0 {
                i -= 1;
                if self.notes[i].urgency != Urgency::Critical {
                    self.remove(i, Reason::Dismissed, &mut fx);
                }
            }
        }
        fx.extend(self.notify(
            Incoming {
                id: DND_ID,
                sender: String::new(),
                app: "Notifications".into(),
                summary: format!("Do Not Disturb {}", if self.dnd { "on" } else { "off" }),
                body: String::new(),
                actions: Vec::new(),
                urgency: Urgency::Low,
                timeout: Some(Duration::from_secs(2)),
                icon: None,
                photo: false,
                image: None,
                bypass_dnd: true,
            },
            now,
        ));
        fx
    }
}

/// Turns Do Not Disturb on or off, from `min-shell dnd`.
pub fn dnd() {
    if let Some(tx) = TX.get() {
        let _ = tx.unbounded_send(Event::Dnd);
    }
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
    let _ = TX.set(tx.clone());
    // another notification daemon must not take the OSD and clipboard down with it
    let dbus = notify::serve(tx.clone())
        .inspect_err(|e| eprintln!("notifications disabled: {e}"))
        .ok();

    cx.spawn(async move |cx| {
        let mut stack = Stack::default();
        let mut toasts: Option<WindowHandle<Toasts>> = None;
        // which toasts the window was opened for, and how tall each is
        let mut layout: Vec<(u32, u32)> = Vec::new();
        let mut ticking = false;

        while let Some(event) = rx.next().await {
            let now = Instant::now();
            let fx = match event {
                Event::Notify(inc) => stack.notify(inc, now),
                Event::Close(id, reason) => stack.close(id, reason, now),
                Event::Expire(id, seq) => stack.expire(id, seq, now),
                Event::Hover(id, on) => stack.hover(id, on, now),
                Event::Action(id, key) => stack.action(id, key, now),
                Event::Dnd => stack.toggle_dnd(now),
                Event::Tick => {
                    ticking = false;
                    Effects::default()
                }
            };

            for (id, seq, delay) in fx.timers {
                after(cx, tx.clone(), delay, Event::Expire(id, seq));
            }
            if let (Some(conn), false) = (&dbus, fx.signals.is_empty()) {
                // one task, so the signals leave in order and never block the loop
                let conn = conn.clone();
                cx.background_spawn(async move {
                    for s in &fx.signals {
                        if let Err(e) = notify::emit(&conn, s) {
                            eprintln!("notifications: signal: {e}");
                        }
                    }
                })
                .detach();
            }

            let shown: Vec<Note> = stack.notes.iter().take(view::MAX).cloned().collect();
            let wanted: Vec<(u32, u32)> = shown
                .iter()
                .map(|n| (n.id, view::height(n) as u32))
                .collect();
            if !shown.is_empty() && !ticking {
                ticking = true;
                after(cx, tx.clone(), TICK, Event::Tick);
            }

            // Same toasts at the same sizes: update in place, so nothing flickers and the
            // pointer stays over its toast. Otherwise the layer surface is opened again,
            // which is simpler and more reliable than resizing it.
            let updated = wanted == layout
                && toasts.is_some_and(|w| {
                    let shown = shown.clone();
                    cx.update(|cx| {
                        w.update(cx, |t, _, cx| {
                            t.notes = shown;
                            cx.notify();
                        })
                        .is_ok()
                    })
                });
            if updated {
                continue;
            }
            if let Some(w) = toasts.take() {
                let _ = cx.update(|cx| w.update(cx, |_, win, _| win.remove_window()));
            }
            layout = wanted;
            if !shown.is_empty() {
                let h = shown.iter().map(view::height).sum::<f32>()
                    + (shown.len() - 1) as f32 * view::GAP;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn inc(id: u32, urgency: Urgency, timeout: Option<u64>) -> Incoming {
        Incoming {
            id,
            sender: ":1.5".into(),
            app: "app".into(),
            summary: format!("summary {id}"),
            body: String::new(),
            actions: Vec::new(),
            urgency,
            timeout: timeout.map(Duration::from_secs),
            icon: None,
            photo: false,
            image: None,
            bypass_dnd: false,
        }
    }

    fn closed(fx: &Effects) -> Vec<(u32, Reason)> {
        fx.signals
            .iter()
            .filter_map(|s| match s.what {
                What::Closed(r) => Some((s.id, r)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn only_visible_toasts_run_out() {
        let now = Instant::now();
        let mut s = Stack::default();
        let mut timers = 0;
        for id in 1..=view::MAX as u32 + 2 {
            timers += s.notify(inc(id, Urgency::Normal, Some(5)), now).timers.len();
        }
        assert_eq!(timers, view::MAX);
        // a free slot starts the clock of the first one waiting
        let fx = s.close(1, Reason::Dismissed, now);
        assert_eq!(fx.timers.len(), 1);
        assert_eq!(fx.timers[0].0, view::MAX as u32 + 1);
    }

    #[test]
    fn expiry_tells_the_app() {
        let now = Instant::now();
        let mut s = Stack::default();
        let fx = s.notify(inc(1, Urgency::Normal, Some(5)), now);
        let (id, seq, _) = fx.timers[0];
        let fx = s.expire(id, seq, now);
        assert_eq!(closed(&fx), [(1, Reason::Expired)]);
        assert!(s.notes.is_empty());
    }

    #[test]
    fn hovering_pauses_and_leaving_resumes() {
        let now = Instant::now();
        let mut s = Stack::default();
        let (id, old, _) = s.notify(inc(1, Urgency::Normal, Some(5)), now).timers[0];
        s.hover(id, true, now + Duration::from_secs(2));
        // the timer that was already on its way no longer counts
        assert!(s.expire(id, old, now + Duration::from_secs(5)).signals.is_empty());
        let fx = s.hover(id, false, now + Duration::from_secs(9));
        let (_, seq, left) = fx.timers[0];
        assert_eq!(left, Duration::from_secs(3));
        assert_eq!(closed(&s.expire(id, seq, now)), [(1, Reason::Expired)]);
    }

    #[test]
    fn replacing_keeps_the_place_and_restarts_the_clock() {
        let now = Instant::now();
        let mut s = Stack::default();
        s.notify(inc(1, Urgency::Normal, Some(5)), now);
        s.notify(inc(2, Urgency::Normal, Some(5)), now);
        let fx = s.notify(inc(1, Urgency::Normal, Some(5)), now + Duration::from_secs(3));
        assert_eq!(s.notes[0].id, 1);
        assert_eq!(fx.timers.len(), 1);
    }

    #[test]
    fn a_burst_of_the_same_text_is_shown_once() {
        let now = Instant::now();
        let mut s = Stack::default();
        let again = |id| Incoming {
            summary: "same".into(),
            ..inc(id, Urgency::Normal, Some(5))
        };
        s.notify(again(1), now);
        s.notify(again(2), now + Duration::from_millis(300));
        assert_eq!(s.notes.len(), 1);
        s.notify(again(3), now + Duration::from_secs(2));
        assert_eq!(s.notes.len(), 2);
    }

    #[test]
    fn do_not_disturb_lets_only_critical_through() {
        let now = Instant::now();
        let mut s = Stack::default();
        s.notify(inc(1, Urgency::Normal, Some(5)), now);
        s.notify(inc(2, Urgency::Critical, None), now);
        let fx = s.toggle_dnd(now);
        assert_eq!(closed(&fx), [(1, Reason::Dismissed)]);
        assert!(s.notes.iter().any(|n| n.id == 2));
        // the notice itself is shown, and so are new critical ones
        assert!(s.notes.iter().any(|n| n.id == DND_ID));
        s.notify(inc(3, Urgency::Normal, Some(5)), now);
        s.notify(inc(4, Urgency::Critical, None), now);
        assert!(!s.notes.iter().any(|n| n.id == 3));
        assert!(s.notes.iter().any(|n| n.id == 4));
    }

    #[test]
    fn an_action_goes_to_the_app_and_closes_the_toast() {
        let now = Instant::now();
        let mut s = Stack::default();
        s.notify(inc(1, Urgency::Normal, Some(5)), now);
        let fx = s.action(1, "default".into(), now);
        assert!(matches!(fx.signals[0].what, What::Action(_)));
        assert!(matches!(fx.signals[1].what, What::Closed(Reason::Dismissed)));
    }
}
