use std::time::Duration;

use gpui::{
    AnyElement, AppContext, Context, Div, FocusHandle, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, ScrollHandle, SharedString, StatefulInteractiveElement,
    Styled, Window, div, prelude::FluentBuilder, px, rgb,
};

use super::nm::{self, Adapter, Network, Res, Security, Snapshot};

// Figma colours
const BG: u32 = 0x171c1e;
const PANE: u32 = 0x1b2023;
const SUNKEN: u32 = 0x121719;
const KEY: u32 = 0x252d30;
const BORDER: u32 = 0x333e42;
const TEXT: u32 = 0xeaf1ed;
const SOFT: u32 = 0xa6b3b6;
const MUTED: u32 = 0x8c9da1;
const GREEN: u32 = 0xc4f494;
const SEL_BG: u32 = 0x2a382d;
const SEL_BORDER: u32 = 0x526b50;
const AMBER: u32 = 0xf2d08a;
const AMBER_BG: u32 = 0x332c20;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Wifi,
    Ethernet,
}

struct Join {
    /// None = hidden network
    target: Option<Network>,
    ssid: String,
    security: Security,
    password: String,
    field: usize, // 0 name, 1 security, 2 password
}

enum View {
    Details,
    Join(Join),
    Share {
        ssid: String,
        password: Option<String>,
        width: usize,
        dark: Vec<bool>,
    },
}

pub struct NetMan {
    focus: FocusHandle,
    scroll: ScrollHandle,
    data: Snapshot,
    tab: Tab,
    view: View,
    insert: bool,
    selected: usize,
    confirm_disconnect: bool,
    busy: Option<String>,
    error: Option<String>,
}

impl NetMan {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);

        // cached list immediately, then a real scan
        cx.spawn(async move |this, cx| {
            let cached = cx.background_spawn(async { nm::snapshot(false) }).await;
            let _ = this.update(cx, |this, cx| this.apply(cached, cx));
            let _ = this.update(cx, |this, cx| this.rescan(cx));
            loop {
                cx.background_executor().timer(Duration::from_secs(5)).await;
                let fresh = cx.background_spawn(async { nm::snapshot(false) }).await;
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
            tab: Tab::Wifi,
            view: View::Details,
            insert: false,
            selected: 0,
            confirm_disconnect: false,
            busy: Some("Loading".into()),
            error: None,
        }
    }

    fn networks(&self) -> Vec<&Network> {
        self.data.networks.iter().collect()
    }
    fn adapters(&self) -> Vec<&Adapter> {
        self.data.adapters.iter().collect()
    }
    fn count(&self) -> usize {
        match self.tab {
            Tab::Wifi => self.networks().len(),
            Tab::Ethernet => self.adapters().len(),
        }
    }
    fn key_of_selected(&self) -> Option<String> {
        match self.tab {
            Tab::Wifi => self.networks().get(self.selected).map(|n| n.ssid.clone()),
            Tab::Ethernet => self.adapters().get(self.selected).map(|a| a.dev.clone()),
        }
    }

    /// Replace the data but keep the same row selected.
    fn apply(&mut self, result: Res<Snapshot>, cx: &mut Context<Self>) {
        let key = self.key_of_selected();
        self.busy = None;
        match result {
            Ok(data) => self.data = data,
            Err(e) => self.error = Some(e),
        }
        let at = match self.tab {
            Tab::Wifi => self
                .networks()
                .iter()
                .position(|n| Some(&n.ssid) == key.as_ref()),
            Tab::Ethernet => self
                .adapters()
                .iter()
                .position(|a| Some(&a.dev) == key.as_ref()),
        };
        self.selected = at
            .unwrap_or(self.selected)
            .min(self.count().saturating_sub(1));
        cx.notify();
    }

    /// Run a blocking nmcli job off the UI thread, then refresh.
    fn run(
        &mut self,
        label: impl Into<String>,
        rescan: bool,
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
                .background_spawn(async move { (job(), nm::snapshot(rescan)) })
                .await;
            let _ = this.update(cx, |this, cx| {
                match done {
                    Ok(()) => {
                        if matches!(this.view, View::Join(_)) {
                            this.view = View::Details;
                            this.insert = false;
                        }
                    }
                    Err(e) => this.error = Some(e),
                }
                this.apply(data, cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn rescan(&mut self, cx: &mut Context<Self>) {
        self.run("Scanning", true, cx, || Ok(()));
    }

    fn select(&mut self, index: usize) {
        self.selected = index.min(self.count().saturating_sub(1));
        self.scroll.scroll_to_item(self.selected);
        self.view = View::Details;
        self.insert = false;
        self.confirm_disconnect = false;
        self.error = None;
    }

    fn switch(&mut self, tab: Tab) {
        if self.tab != tab {
            self.tab = tab;
            self.select(0);
        }
    }

    fn open_join(&mut self, target: Option<Network>) {
        let field = if target.is_some() { 2 } else { 0 };
        self.view = View::Join(Join {
            target,
            ssid: String::new(),
            security: Security::Wpa2,
            password: String::new(),
            field,
        });
        self.insert = true;
    }

    fn connect_selected(&mut self, cx: &mut Context<Self>) {
        match self.tab {
            Tab::Wifi => {
                let Some(n) = self.networks().get(self.selected).map(|n| (*n).clone()) else {
                    return;
                };
                if n.in_use {
                    return;
                }
                let label = format!("Connecting to {}", n.ssid);
                if let Some(p) = n.profile.clone() {
                    self.run(label, false, cx, move || nm::up(&p.uuid));
                } else if n.is_enterprise() {
                    self.error = Some("802.1X is not supported; set it up with nmtui".into());
                } else if n.is_open() {
                    self.run(label, false, cx, move || nm::join(&n, ""));
                } else {
                    self.open_join(Some(n));
                }
            }
            Tab::Ethernet => {
                let Some(a) = self.adapters().get(self.selected).map(|a| (*a).clone()) else {
                    return;
                };
                if !a.connected {
                    self.run(format!("Connecting {}", a.dev), false, cx, move || {
                        nm::connect_device(&a.dev)
                    });
                }
            }
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let View::Join(j) = &self.view else { return };
        let (target, ssid, security, password) = (
            j.target.clone(),
            j.ssid.clone(),
            j.security,
            j.password.clone(),
        );
        let needs_password = target.is_some() || security != Security::Open;
        if target.is_none() && ssid.is_empty() {
            self.error = Some("Network name is required".into());
        } else if needs_password && password.len() < 8 {
            self.error = Some("Password needs at least 8 characters".into());
        } else if let Some(net) = target {
            self.run(
                format!("Connecting to {}", net.ssid),
                false,
                cx,
                move || nm::join(&net, &password),
            );
        } else {
            let password = if security == Security::Open {
                String::new()
            } else {
                password
            };
            self.run(format!("Connecting to {ssid}"), false, cx, move || {
                nm::join_hidden(&ssid, security, &password)
            });
        }
    }

    fn share(&mut self, cx: &mut Context<Self>) {
        let Some(net) = self.networks().get(self.selected).map(|n| (*n).clone()) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let ssid = net.ssid.clone();
            let payload = cx.background_spawn(async move { nm::share(&net) }).await;
            let _ = this.update(cx, |this, cx| {
                let encoded = payload.and_then(|(payload, password)| {
                    let code = qrcode::QrCode::new(payload).map_err(|e| e.to_string())?;
                    Ok((code, password))
                });
                match encoded {
                    Ok((code, password)) => {
                        let dark = code
                            .to_colors()
                            .iter()
                            .map(|c| *c == qrcode::Color::Dark)
                            .collect();
                        this.view = View::Share {
                            ssid,
                            password,
                            width: code.width(),
                            dark,
                        };
                    }
                    Err(e) => this.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Text typed by this key press, including ctrl-v paste.
    fn edit(text: &mut String, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        if k.modifiers.control {
            match k.key.as_str() {
                "u" => text.clear(),
                "v" => {
                    if let Some(clip) = cx.read_from_clipboard().and_then(|c| c.text()) {
                        text.extend(clip.chars().filter(|c| !c.is_control()));
                    }
                }
                _ => {}
            }
        } else if k.key == "backspace" {
            text.pop();
        } else if !k.modifiers.alt && !k.modifiers.platform {
            if let Some(ch) = &k.key_char {
                text.extend(ch.chars().filter(|c| !c.is_control()));
            }
        }
    }

    fn on_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = e.keystroke.key.as_str();
        let typed = e.keystroke.key_char.as_deref().unwrap_or(k);

        if self.insert {
            if let View::Join(j) = &mut self.view {
                let fields: &[usize] = match (&j.target, j.security) {
                    (Some(_), _) => &[2],
                    (None, Security::Open) => &[0, 1],
                    (None, _) => &[0, 1, 2],
                };
                match k {
                    "escape" => self.insert = false,
                    "enter" => self.submit(cx),
                    "tab" => {
                        let at = fields.iter().position(|f| *f == j.field).unwrap_or(0);
                        let step = if e.keystroke.modifiers.shift {
                            fields.len() - 1
                        } else {
                            1
                        };
                        j.field = fields[(at + step) % fields.len()];
                    }
                    "space" if j.field == 1 => j.security = j.security.next(),
                    _ if j.field == 0 => Self::edit(&mut j.ssid, e, cx),
                    _ if j.field == 2 => Self::edit(&mut j.password, e, cx),
                    _ => {}
                }
            }
            cx.notify();
            return;
        }

        // normal mode
        if !matches!(self.view, View::Details) {
            match k {
                "escape" => {
                    self.view = View::Details;
                    self.error = None;
                }
                "i" if matches!(self.view, View::Join(_)) => self.insert = true,
                "enter" => self.submit(cx),
                _ => {}
            }
            cx.notify();
            return;
        }

        let confirming = std::mem::take(&mut self.confirm_disconnect);
        let wifi = self.tab == Tab::Wifi;
        match typed {
            "escape" if confirming => {}
            "escape" => return window.remove_window(), // closes this window, not the daemon
            "j" | "down" => self.select(self.selected + 1),
            "k" | "up" => self.select(self.selected.saturating_sub(1)),
            "h" | "left" => self.switch(Tab::Wifi),
            "l" | "right" => self.switch(Tab::Ethernet),
            "enter" if !confirming => self.connect_selected(cx),
            "r" => self.rescan(cx),
            "w" => {
                let on = !self.data.wifi_on;
                self.run(
                    if on {
                        "Turning Wi-Fi on"
                    } else {
                        "Turning Wi-Fi off"
                    },
                    on,
                    cx,
                    move || nm::set_wifi(on),
                );
            }
            "a" if wifi => self.open_join(None),
            "s" if wifi => {
                if self.networks().get(self.selected).is_some_and(|n| n.in_use) {
                    self.share(cx)
                }
            }
            "t" => {
                let current = if wifi {
                    self.networks()
                        .get(self.selected)
                        .and_then(|n| n.profile.as_ref())
                        .map(|p| (p.uuid.clone(), p.autoconnect))
                } else {
                    self.adapters()
                        .get(self.selected)
                        .and_then(|a| a.uuid.clone().map(|u| (u, a.autoconnect)))
                };
                if let Some((uuid, on)) = current {
                    self.run("Saving", false, cx, move || nm::set_autoconnect(&uuid, !on));
                }
            }
            // "d" asks, a second "d" (or enter) does it
            "d" | "enter" => {
                let dev = if wifi {
                    self.networks()
                        .get(self.selected)
                        .filter(|n| n.in_use)
                        .and(self.data.wifi_dev.clone())
                } else {
                    self.adapters()
                        .get(self.selected)
                        .filter(|a| a.connected)
                        .map(|a| a.dev.clone())
                };
                if let Some(dev) = dev {
                    if confirming {
                        self.run("Disconnecting", false, cx, move || nm::disconnect(&dev));
                    } else {
                        self.confirm_disconnect = true;
                    }
                }
            }
            _ => {}
        }
        cx.notify();
    }
}

// ---------- drawing ----------

fn row() -> Div {
    div().flex().items_center()
}
fn col() -> Div {
    div().flex().flex_col()
}
fn text(s: impl Into<SharedString>, size: f32, color: u32) -> Div {
    div()
        .text_size(px(size))
        .line_height(px(size + 5.))
        .text_color(rgb(color))
        .child(s.into())
}
fn bold(s: impl Into<SharedString>, size: f32, color: u32) -> Div {
    text(s, size, color).font_weight(FontWeight::BOLD)
}
fn keycap(k: &'static str, color: u32) -> Div {
    div()
        .px(px(5.))
        .py(px(1.))
        .bg(rgb(KEY))
        .border_1()
        .border_color(rgb(BORDER))
        .child(text(k, 10., color))
}
fn chip(s: &'static str, fg: u32, bg: u32) -> Div {
    div()
        .px(px(7.))
        .py(px(2.))
        .bg(rgb(bg))
        .child(bold(s, 10., fg))
}
fn properties(list: Vec<(&'static str, String)>) -> Div {
    col()
        .px(px(11.))
        .py(px(4.))
        .bg(rgb(SUNKEN))
        .border_1()
        .border_color(rgb(BORDER))
        .children(list.into_iter().map(|(label, value)| {
            row()
                .h(px(25.))
                .justify_between()
                .child(text(label, 11., SOFT))
                .child(text(value, 11., TEXT))
        }))
}
fn command(k: &'static str, label: &'static str, state: &'static str) -> Div {
    row()
        .h(px(29.))
        .gap(px(9.))
        .child(keycap(k, GREEN))
        .child(text(label, 11., TEXT).flex_1())
        .child(text(state, 10., SOFT))
}
fn field(
    label: &'static str,
    value: String,
    placeholder: &'static str,
    focused: bool,
    cursor: bool,
) -> Div {
    let empty = value.is_empty();
    col().gap(px(4.)).child(bold(label, 11., TEXT)).child(
        row()
            .h(px(33.))
            .px(px(9.))
            .gap(px(6.))
            .bg(rgb(SUNKEN))
            .border_1()
            .border_color(rgb(if focused { AMBER } else { BORDER }))
            .overflow_hidden()
            .when(!empty, |d| d.child(text(value, 11., TEXT)))
            .when(cursor, |d| {
                d.child(div().w(px(6.)).h(px(13.)).flex_none().bg(rgb(AMBER)))
            })
            .when(empty, |d| d.child(text(placeholder, 11., MUTED))),
    )
}

impl NetMan {
    fn browser(&self, cx: &mut Context<Self>) -> Div {
        let wifi = self.tab == Tab::Wifi;
        let tab = |id: &'static str, label: &'static str, t: Tab, cx: &mut Context<Self>| {
            let on = self.tab == t;
            div()
                .id(id)
                .flex_1()
                .h(px(26.))
                .flex()
                .items_center()
                .justify_center()
                .border_1()
                .border_color(rgb(if on { BORDER } else { SUNKEN }))
                .when(on, |d| d.bg(rgb(KEY)))
                .child(if on {
                    bold(label, 11., TEXT)
                } else {
                    text(label, 11., MUTED)
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.switch(t);
                    cx.notify();
                }))
        };
        // the list goes quiet while the right pane shows a form or a QR code
        let aside = !matches!(self.view, View::Details);

        // (title, summary, metric, connected)
        let rows: Vec<(String, String, String, bool)> = match self.tab {
            Tab::Wifi => self
                .networks()
                .iter()
                .map(|n| {
                    let first = if n.in_use {
                        "Connected"
                    } else {
                        n.short_security()
                    };
                    (
                        n.ssid.clone(),
                        format!("{first} · {}", n.band()),
                        format!("{}%", n.signal),
                        n.in_use,
                    )
                })
                .collect(),
            Tab::Ethernet => self
                .adapters()
                .iter()
                .map(|a| {
                    let state = if a.connected {
                        "Connected"
                    } else if a.carrier {
                        "Disconnected"
                    } else {
                        "No cable"
                    };
                    let speed = a.speed.map(speed_label).unwrap_or_default();
                    (
                        a.name.clone(),
                        format!("{} · {state}", a.dev),
                        speed,
                        a.connected,
                    )
                })
                .collect(),
        };
        let found = format!("{} found", rows.len());

        col()
            .w(px(288.))
            .h_full()
            .flex_none()
            .p(px(12.))
            .gap(px(9.))
            .child(
                row()
                    .p(px(3.))
                    .gap(px(4.))
                    .bg(rgb(SUNKEN))
                    .child(tab("wifi", "Wi-Fi", Tab::Wifi, cx))
                    .child(tab("eth", "Ethernet", Tab::Ethernet, cx)),
            )
            .child(
                row()
                    .justify_between()
                    .px(px(2.))
                    .child(bold(if wifi { "NETWORKS" } else { "ADAPTERS" }, 10., MUTED))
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
        let (crumb, badge, body): (&'static str, Option<Div>, AnyElement) = match &self.view {
            View::Join(j) => {
                let badge = self.insert.then(|| chip("Editing", AMBER, AMBER_BG));
                let hidden = j.target.is_none();
                let title = j
                    .target
                    .as_ref()
                    .map_or("Join hidden Wi-Fi".to_string(), |n| {
                        format!("Join {}", n.ssid)
                    });
                let guide = j.target.as_ref().map_or(
                    "Enter the exact network name and security type.".to_string(),
                    |n| {
                        format!(
                            "{} · {} · {}% signal",
                            n.long_security(),
                            n.band(),
                            n.signal
                        )
                    },
                );
                let dots = "•".repeat(j.password.chars().count().min(48));
                let at = |f: usize| self.insert && j.field == f;
                let body = col()
                    .gap(px(11.))
                    .child(bold(title, 20., TEXT).truncate())
                    .child(text(guide, 11., MUTED))
                    .when(hidden, |d| {
                        d.child(field(
                            "Network name (SSID)",
                            j.ssid.clone(),
                            "Enter network name…",
                            at(0),
                            at(0),
                        ))
                        .child(
                            col().gap(px(4.)).child(bold("Security", 11., TEXT)).child(
                                row()
                                    .h(px(33.))
                                    .px(px(9.))
                                    .justify_between()
                                    .border_1()
                                    .border_color(rgb(if at(1) { AMBER } else { BORDER }))
                                    .child(text(j.security.label(), 11., TEXT))
                                    .child(text("Space", 10., MUTED)),
                            ),
                        )
                    })
                    .when(!hidden || j.security != Security::Open, |d| {
                        d.child(field(
                            "Network password",
                            dots,
                            "Enter network password…",
                            at(2),
                            at(2),
                        ))
                    })
                    .child(text(
                        if hidden {
                            "Esc twice to cancel."
                        } else {
                            "Enter the network password to connect."
                        },
                        10.,
                        MUTED,
                    ));
                ("WI-FI / JOIN", badge, body.into_any_element())
            }
            View::Share {
                ssid,
                password,
                width,
                dark,
            } => {
                let cell = (169 / width).max(1) as f32;
                let qr = col()
                    .p(px(20.))
                    .bg(rgb(0xffffff))
                    .children(dark.chunks(*width).map(|line| {
                        row().children(line.chunk_by(|a, b| a == b).map(|run| {
                            div()
                                .w(px(cell * run.len() as f32))
                                .h(px(cell))
                                .when(run[0], |d| d.bg(rgb(BG)))
                        }))
                    }));
                let body = col()
                    .flex_1()
                    .min_h_0()
                    .items_center()
                    .justify_center()
                    .gap(px(11.))
                    .bg(rgb(SUNKEN))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .child(bold(format!("Share {ssid}"), 17., TEXT))
                    .child(qr)
                    .children(
                        password
                            .as_ref()
                            .map(|p| text(format!("Password: {p}"), 11., SOFT)),
                    );
                ("WI-FI / SHARE", None, body.into_any_element())
            }
            View::Details => self.details(),
        };
        let message = if let Some(busy) = &self.busy {
            Some((format!("{busy}…"), AMBER))
        } else if self.confirm_disconnect {
            Some(("Disconnect? Press d again".to_string(), AMBER))
        } else {
            self.error.clone().map(|e| (e, 0xf29a9a))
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

    fn details(&self) -> (&'static str, Option<Div>, AnyElement) {
        let connected = || Some(chip("Connected", GREEN, SEL_BG));
        let empty = |msg: &'static str| col().gap(px(8.)).child(text(msg, 12., MUTED));
        let body =
            |title: String, sub: String, props: Vec<(&'static str, String)>, commands: Vec<Div>| {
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
            };
        match self.tab {
            Tab::Wifi => {
                let Some(n) = self.networks().get(self.selected).copied() else {
                    let msg = if !self.data.wifi_on {
                        "Wi-Fi is off. Press w to turn it on."
                    } else if self.data.wifi_dev.is_none() {
                        "No Wi-Fi adapter found."
                    } else {
                        "No networks. Press r to rescan."
                    };
                    return ("WI-FI / CONNECTION", None, empty(msg).into_any_element());
                };
                let quality = match n.signal {
                    75.. => "Excellent",
                    50.. => "Good",
                    25.. => "Fair",
                    _ => "Weak",
                };
                let mut props = vec![
                    ("Signal", format!("{}% · {quality}", n.signal)),
                    ("Security", n.long_security()),
                    ("Band", n.band().to_string()),
                ];
                let mut commands = Vec::new();
                if n.in_use {
                    props.push(("IPv4 address", self.data.wifi_ip.clone()));
                    commands.push(command("s", "Share Wi-Fi QR", ""));
                } else {
                    commands.push(command(
                        "↵",
                        "Connect",
                        if n.profile.is_some() { "Saved" } else { "" },
                    ));
                }
                if let Some(p) = &n.profile {
                    commands.push(command(
                        "t",
                        "Auto-connect",
                        if p.autoconnect { "On" } else { "Off" },
                    ));
                }
                if n.in_use {
                    commands.push(command("d", "Disconnect…", ""));
                }
                commands.push(command("w", "Wi-Fi", "On"));
                let sub = format!(
                    "Wireless · {}",
                    self.data.wifi_dev.clone().unwrap_or_default()
                );
                (
                    "WI-FI / CONNECTION",
                    n.in_use.then(connected).flatten(),
                    body(n.ssid.clone(), sub, props, commands),
                )
            }
            Tab::Ethernet => {
                let Some(a) = self.adapters().get(self.selected).copied() else {
                    return (
                        "ETHERNET / ADAPTER",
                        None,
                        empty("No Ethernet adapter found.").into_any_element(),
                    );
                };
                let method = match a.method.as_str() {
                    "auto" => "Automatic (DHCP)",
                    "manual" => "Manual",
                    "" => "—",
                    other => other,
                };
                let dash = |s: &str| {
                    if s.is_empty() {
                        "—".to_string()
                    } else {
                        s.to_string()
                    }
                };
                let props = vec![
                    (
                        "Link speed",
                        a.speed.map(speed_label).unwrap_or_else(|| "—".into()),
                    ),
                    (
                        "Cable",
                        if a.carrier { "Connected" } else { "Unplugged" }.to_string(),
                    ),
                    ("IPv4 method", method.to_string()),
                    ("IPv4 address", dash(&a.ip)),
                ];
                let mut commands = Vec::new();
                if !a.connected {
                    commands.push(command("↵", "Connect", ""));
                }
                if a.uuid.is_some() {
                    commands.push(command(
                        "t",
                        "Auto-connect",
                        if a.autoconnect { "On" } else { "Off" },
                    ));
                }
                if a.connected {
                    commands.push(command("d", "Disconnect…", ""));
                }
                let sub = format!("Ethernet · {}", a.dev);
                (
                    "ETHERNET / ADAPTER",
                    a.connected.then(connected).flatten(),
                    body(a.name.clone(), sub, props, commands),
                )
            }
        }
    }
}

impl Render for NetMan {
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

fn speed_label(mbps: u32) -> String {
    if mbps >= 1000 {
        format!("{} Gbps", mbps as f32 / 1000.)
    } else {
        format!("{mbps} Mbps")
    }
}
