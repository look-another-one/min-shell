use std::time::Duration;

use futures::StreamExt;
use gpui::{
    AnyElement, AppContext, Context, Div, FocusHandle, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, ScrollHandle, StatefulInteractiveElement, Styled, Window,
    div, prelude::FluentBuilder, px, rgb,
};

use super::bt::{self, Prompt, Res, Snapshot};
use crate::network::view::{
    AMBER, BG, BORDER, GREEN, KEY, MUTED, PANE, SEL_BG, SEL_BORDER, SOFT, SUNKEN, TEXT, bold, chip,
    col, command, properties, row, text,
};

/// What a second key press would confirm.
#[derive(Clone, Copy, PartialEq, Default)]
enum Confirm {
    #[default]
    None,
    Disconnect,
    Forget,
}

pub struct BtMan {
    focus: FocusHandle,
    scroll: ScrollHandle,
    data: Snapshot,
    selected: usize,
    confirm: Confirm,
    /// a pairing question from BlueZ, answered with y / n
    prompt: Option<Prompt>,
    busy: Option<String>,
    error: Option<String>,
}

impl Drop for BtMan {
    fn drop(&mut self) {
        // scanning drains the battery and hurts audio streams: only scan while the window is open
        if let Some(a) = &self.data.adapter {
            let path = a.path.clone();
            std::thread::spawn(move || bt::scan(&path, false));
        }
    }
}

impl BtMan {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);

        let mut prompts = bt::prompts();
        cx.spawn(async move |this, cx| {
            while let Some(p) = prompts.next().await {
                let alive = this.update(cx, |this, cx| {
                    this.prompt = Some(p);
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();

        cx.spawn(async move |this, cx| {
            let first = cx.background_spawn(async { bt::snapshot() }).await;
            let scan = first
                .as_ref()
                .ok()
                .and_then(|s| s.adapter.as_ref())
                .filter(|a| a.powered)
                .map(|a| a.path.clone());
            let _ = this.update(cx, |this, cx| this.apply(first, cx));
            if let Some(path) = scan {
                cx.background_spawn(async move { bt::scan(&path, true) })
                    .await;
            }
            loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let fresh = cx.background_spawn(async { bt::snapshot() }).await;
                let alive = this.update(cx, |this, cx| {
                    if this.busy.is_none() {
                        this.apply(fresh, cx)
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();

        Self {
            focus,
            scroll: ScrollHandle::new(),
            data: Snapshot::default(),
            selected: 0,
            confirm: Confirm::None,
            prompt: None,
            busy: Some("Loading".into()),
            error: None,
        }
    }

    fn selected_device(&self) -> Option<&bt::Device> {
        self.data.devices.get(self.selected)
    }

    fn adapter_path(&self) -> Option<String> {
        self.data.adapter.as_ref().map(|a| a.path.clone())
    }

    /// Replace the data but keep the same row selected.
    fn apply(&mut self, result: Res<Snapshot>, cx: &mut Context<Self>) {
        let key = self.selected_device().map(|d| d.path.clone());
        self.busy = None;
        match result {
            Ok(data) => self.data = data,
            Err(e) => self.error = Some(e),
        }
        let at = self
            .data
            .devices
            .iter()
            .position(|d| Some(&d.path) == key.as_ref());
        self.selected = at
            .unwrap_or(self.selected)
            .min(self.data.devices.len().saturating_sub(1));
        cx.notify();
    }

    /// Run a blocking D-Bus job off the UI thread, then refresh.
    fn run(
        &mut self,
        label: impl Into<String>,
        cx: &mut Context<Self>,
        job: impl FnOnce() -> Res<()> + Send + 'static,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(label.into());
        self.error = None;
        cx.spawn(async move |this, cx| {
            let (done, data) = cx
                .background_spawn(async move { (job(), bt::snapshot()) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.prompt = None;
                if let Err(e) = done {
                    this.error = Some(e);
                }
                this.apply(data, cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn rescan(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self
            .data
            .adapter
            .as_ref()
            .filter(|a| a.powered)
            .map(|a| a.path.clone())
        else {
            return;
        };
        self.run("Scanning", cx, move || {
            bt::scan(&path, false);
            bt::scan(&path, true);
            Ok(())
        });
    }

    fn select(&mut self, index: usize) {
        self.selected = index.min(self.data.devices.len().saturating_sub(1));
        self.scroll.scroll_to_item(self.selected);
        self.confirm = Confirm::None;
        self.error = None;
    }

    fn toggle_power(&mut self, cx: &mut Context<Self>) {
        let Some(a) = self.data.adapter.clone() else {
            return;
        };
        let on = !a.powered;
        let label = if on {
            "Turning Bluetooth on"
        } else {
            "Turning Bluetooth off"
        };
        self.run(label, cx, move || bt::set_power(&a.path, on));
    }

    fn connect_selected(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.selected_device().cloned() else {
            return;
        };
        if d.connected {
            return;
        }
        if d.paired {
            self.run(format!("Connecting to {}", d.name), cx, move || {
                bt::connect(&d.path)
            });
        } else {
            self.run(format!("Pairing with {}", d.name), cx, move || {
                bt::pair(&d.path)
            });
        }
    }

    fn toggle_trusted(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.selected_device().filter(|d| d.paired).cloned() else {
            return;
        };
        self.run("Saving", cx, move || bt::set_trusted(&d.path, !d.trusted));
    }

    /// The first press asks, the second one (same key or enter) does it.
    fn ask(&mut self, kind: Confirm, confirming: Confirm, cx: &mut Context<Self>) {
        let Some(d) = self.selected_device() else {
            return;
        };
        let allowed = match kind {
            Confirm::Disconnect => d.connected,
            Confirm::Forget => d.paired,
            Confirm::None => false,
        };
        if !allowed {
            return;
        }
        if confirming == kind {
            self.confirmed(kind, cx);
        } else {
            self.confirm = kind;
        }
    }

    fn confirmed(&mut self, kind: Confirm, cx: &mut Context<Self>) {
        let Some(path) = self.selected_device().map(|d| d.path.clone()) else {
            return;
        };
        match kind {
            Confirm::Disconnect => self.run("Disconnecting", cx, move || bt::disconnect(&path)),
            Confirm::Forget => {
                if let Some(adapter) = self.adapter_path() {
                    self.run("Forgetting", cx, move || bt::forget(&adapter, &path));
                }
            }
            Confirm::None => {}
        }
    }

    fn on_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = e.keystroke.key.as_str();
        let typed = e.keystroke.key_char.as_deref().unwrap_or(k);

        // BlueZ is waiting for an answer
        if let Some(p) = self.prompt.take() {
            match typed {
                "y" | "enter" => {
                    let _ = p.reply.send(true);
                }
                "n" | "escape" => {
                    let _ = p.reply.send(false);
                }
                _ => self.prompt = Some(p),
            }
            cx.notify();
            return;
        }

        let confirming = std::mem::take(&mut self.confirm);
        match typed {
            "escape" if confirming != Confirm::None => {}
            "escape" => return window.remove_window(), // closes this window, not the daemon
            "j" | "down" => self.select(self.selected + 1),
            "k" | "up" => self.select(self.selected.saturating_sub(1)),
            "enter" if confirming == Confirm::None => self.connect_selected(cx),
            "enter" => self.confirmed(confirming, cx),
            "r" => self.rescan(cx),
            "b" => self.toggle_power(cx),
            "t" => self.toggle_trusted(cx),
            "d" => self.ask(Confirm::Disconnect, confirming, cx),
            "f" => self.ask(Confirm::Forget, confirming, cx),
            _ => {}
        }
        cx.notify();
    }
}

// ---------- drawing ----------

fn body(
    title: String,
    sub: String,
    props: Vec<(&'static str, String)>,
    commands: Vec<Div>,
) -> AnyElement {
    col()
        .gap(px(11.))
        .child(bold(title, 20., TEXT).truncate())
        .child(text(sub, 11., MUTED))
        .child(properties(props))
        .when(!commands.is_empty(), |d| {
            d.child(
                col()
                    .gap(px(2.))
                    .child(bold("COMMANDS", 10., MUTED))
                    .children(commands),
            )
        })
        .into_any_element()
}

fn yes(on: bool) -> String {
    String::from(if on { "Yes" } else { "No" })
}

fn quality(rssi: i16) -> &'static str {
    match rssi {
        -60.. => "Excellent",
        -70.. => "Good",
        -80.. => "Fair",
        _ => "Weak",
    }
}

impl BtMan {
    fn browser(&self, cx: &mut Context<Self>) -> Div {
        let (state, state_color) = match &self.data.adapter {
            None => ("No adapter", MUTED),
            Some(a) if !a.powered => ("Off", MUTED),
            Some(a) if a.scanning => ("On · Scanning", GREEN),
            Some(_) => ("On", GREEN),
        };
        // the list goes quiet while the right pane asks a question
        let aside = self.prompt.is_some();

        // (title, summary, metric, connected)
        let rows: Vec<(String, String, String, bool)> = self
            .data
            .devices
            .iter()
            .map(|d| {
                let kind = d.kind();
                let first = if d.connected {
                    "Connected"
                } else if d.paired {
                    "Paired"
                } else {
                    kind
                };
                let summary = if first == kind {
                    kind.to_string()
                } else {
                    format!("{first} · {kind}")
                };
                let metric = d
                    .battery
                    .map(|b| format!("{b}%"))
                    .or_else(|| d.rssi.map(|r| format!("{r} dBm")))
                    .unwrap_or_default();
                (d.name.clone(), summary, metric, d.connected)
            })
            .collect();
        let found = format!("{} found", rows.len());

        col()
            .w(px(288.))
            .h_full()
            .flex_none()
            .p(px(12.))
            .gap(px(9.))
            .child(
                row()
                    .h(px(32.))
                    .px(px(11.))
                    .justify_between()
                    .bg(rgb(SUNKEN))
                    .child(bold("Bluetooth", 11., TEXT))
                    .child(text(state, 10., state_color)),
            )
            .child(
                row()
                    .justify_between()
                    .px(px(2.))
                    .child(bold("DEVICES", 10., MUTED))
                    .child(text(found, 10., MUTED)),
            )
            .child(
                col()
                    .id("rows")
                    .flex_1()
                    .min_h_0()
                    .gap(px(3.))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(rows.into_iter().enumerate().map(
                        |(i, (title, summary, metric, connected))| {
                            let on = i == self.selected;
                            let green = connected;
                            div()
                                .id(("row", i))
                                .flex()
                                .flex_none()
                                .items_center()
                                .h(px(40.))
                                .px(px(8.))
                                .gap(px(7.))
                                .border_1()
                                .border_color(rgb(if on && !aside {
                                    SEL_BORDER
                                } else if on {
                                    KEY
                                } else {
                                    BG
                                }))
                                .when(on, |d| d.bg(rgb(if aside { KEY } else { SEL_BG })))
                                .child(div().w(px(8.)).child(bold(
                                    if on { "›" } else { "" },
                                    13.,
                                    if aside { SOFT } else { GREEN },
                                )))
                                .child(
                                    col()
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            if on {
                                                bold(title, 12., TEXT)
                                            } else {
                                                text(title, 12., SOFT)
                                            }
                                            .truncate(),
                                        )
                                        .child(
                                            text(summary, 10., if green { GREEN } else { MUTED })
                                                .truncate(),
                                        ),
                                )
                                .child(text(
                                    metric,
                                    10.,
                                    if on && green && !aside { GREEN } else { MUTED },
                                ))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.select(i);
                                    cx.notify();
                                }))
                        },
                    )),
            )
    }

    fn workspace(&self) -> Div {
        let (crumb, badge, body) = match &self.prompt {
            Some(p) => self.pairing(p),
            None => self.details(),
        };
        let message = if let Some(busy) = &self.busy {
            Some((format!("{busy}…"), SOFT))
        } else {
            match self.confirm {
                Confirm::Disconnect => Some(("Disconnect? Press d again".to_string(), AMBER)),
                Confirm::Forget => Some(("Forget device? Press f again".to_string(), AMBER)),
                Confirm::None => self.error.clone().map(|e| (e, 0xf29a9a)),
            }
        };
        let badge = match message {
            Some((m, color)) => Some(text(m, 10., color).min_w_0().truncate()),
            None => badge,
        };
        col()
            .flex_1()
            .h_full()
            .min_w_0()
            .px(px(17.))
            .py(px(14.))
            .gap(px(6.))
            .bg(rgb(PANE))
            .border_l_1()
            .border_color(rgb(BORDER))
            .child(
                row()
                    .h(px(21.))
                    .flex_none()
                    .gap(px(9.))
                    .justify_between()
                    .child(bold(crumb, 10., MUTED).flex_none())
                    .children(badge),
            )
            .child(body)
    }

    fn pairing(&self, p: &Prompt) -> (&'static str, Option<Div>, AnyElement) {
        let name = self
            .data
            .devices
            .iter()
            .find(|d| d.path == p.device)
            .map_or("this device".to_string(), |d| d.name.clone());
        let guide = if p.passkey.is_some() {
            "Check that this code is shown on the device."
        } else {
            "The device wants to pair."
        };
        let body = col()
            .gap(px(11.))
            .child(bold(format!("Pair with {name}"), 20., TEXT).truncate())
            .child(text(guide, 11., MUTED))
            .children(p.passkey.map(|k| {
                col()
                    .h(px(90.))
                    .items_center()
                    .justify_center()
                    .bg(rgb(SUNKEN))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .child(bold(format!("{k:06}"), 28., GREEN))
            }))
            .child(
                col()
                    .gap(px(2.))
                    .child(bold("COMMANDS", 10., MUTED))
                    .child(command("y", "Confirm", ""))
                    .child(command("n", "Reject", "")),
            );
        ("BLUETOOTH / PAIR", None, body.into_any_element())
    }

    fn details(&self) -> (&'static str, Option<Div>, AnyElement) {
        const CRUMB: &str = "BLUETOOTH / DEVICE";
        let empty = |msg: &'static str| col().gap(px(8.)).child(text(msg, 12., MUTED));
        let Some(adapter) = &self.data.adapter else {
            return (
                CRUMB,
                None,
                empty("No Bluetooth adapter found.").into_any_element(),
            );
        };
        let Some(d) = self.selected_device() else {
            let msg = if !adapter.powered {
                "Bluetooth is off. Press b to turn it on."
            } else {
                "No devices yet. Press r to rescan."
            };
            return (CRUMB, None, empty(msg).into_any_element());
        };

        let mut props = vec![
            ("Type", d.kind().to_string()),
            ("Address", d.addr.clone()),
            ("Paired", yes(d.paired)),
            ("Trusted", yes(d.trusted)),
        ];
        if let Some(b) = d.battery {
            props.push(("Battery", format!("{b}%")));
        }
        if let Some(r) = d.rssi {
            props.push(("Signal", format!("{r} dBm · {}", quality(r))));
        }

        let mut commands = Vec::new();
        if !d.connected {
            let label = if d.paired {
                "Connect"
            } else {
                "Pair & connect"
            };
            commands.push(command("↵", label, ""));
        }
        if d.paired {
            commands.push(command(
                "t",
                "Trusted",
                if d.trusted { "On" } else { "Off" },
            ));
        }
        if d.connected {
            commands.push(command("d", "Disconnect…", ""));
        }
        if d.paired {
            commands.push(command("f", "Forget…", ""));
        }
        commands.push(command(
            "r",
            "Rescan",
            if adapter.scanning { "Scanning" } else { "" },
        ));
        commands.push(command(
            "b",
            "Bluetooth",
            if adapter.powered { "On" } else { "Off" },
        ));

        let sub = format!("{} · {}", d.kind(), d.addr);
        let badge = d.connected.then(|| chip("Connected", GREEN, SEL_BG));
        (CRUMB, badge, body(d.name.clone(), sub, props, commands))
    }
}

impl Render for BtMan {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        col()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .overflow_hidden()
            .bg(rgb(BG))
            .border_1()
            .border_color(rgb(BORDER))
            .font_family("JetBrains Mono")
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.browser(cx))
                    .child(self.workspace()),
            )
    }
}
