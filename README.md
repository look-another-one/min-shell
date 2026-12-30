# min-shell

One binary for the bar, app launcher, clipboard history, network manager,
Bluetooth manager, OSD and notifications. Built with GPUI for Wayland and MangoWM.

## Commands

    min-shell daemon     bar, OSD, notifications, clipboard history (start once per session)
    min-shell launcher   open/close the app launcher (needs the daemon)
    min-shell clip       open/close the clipboard history (needs the daemon)
    min-shell net        open/close the network manager (needs the daemon, uses nmcli)
    min-shell bt         open/close the Bluetooth manager (needs the daemon, uses BlueZ)
    min-shell shot       screenshot and annotate a region of the frozen screen (needs the daemon)
    min-shell time       open/close screen time per app (needs the daemon)
    min-shell dnd        turn Do Not Disturb on or off (needs the daemon)

The daemon owns every window. Other invocations talk to it over
`$XDG_RUNTIME_DIR/min-shell.sock`, which also acts as the single-instance lock.
The layer-shell options and shared IPC live in `src/ipc.rs`.

## Screen time

The daemon adds 5 s to the focused app every 5 s (`get focusing-client`), and
pauses after 2 minutes without input unless something inhibits idle, such as a
video. `min-shell time` shows today or the last 7 days (`Tab`). Data is in
`$XDG_DATA_HOME/min-shell/screentime.db`.

## Bar

Started by the daemon on every monitor. Needs `MANGO_INSTANCE_SIGNATURE` (set by
MangoWM) and a Nerd Font (JetBrainsMono Nerd Font). It reads MangoWM tags,
windows and monitors over Mango's IPC socket, polls
CPU/RAM/temperature/battery/Wi-Fi/ Bluetooth/volume, and hosts
StatusNotifierItem tray icons.

- Click a tag to view it; click a client icon to focus it.
- Tray icons: left click activates, middle click secondary action, right click
  opens the menu. Only one program can host the tray, so stop other bars.
- Wi-Fi icon opens the network manager, Bluetooth icon the Bluetooth manager; speaker toggles mute, scroll changes
  volume.
- Icons appear next to the clock while the microphone (orange), camera (green)
  or a screen share (red) is in use. Microphone and screen share come from
  PipeWire links (`pw-dump --monitor`); the camera also from programs holding
  `/dev/video*`. Screen share is recognised by the `xdpw-stream` of
  xdg-desktop-portal-wlr. Capture through wlr-screencopy (`grim`, `wf-recorder`)
  is not seen.

## Launcher

Search apps (and evaluate simple expressions with the built-in calculator) by
typing. `Up`/`Down` move the selection, `Enter` launches the app (or copies the
calculator result), `Esc` closes. App list and icons are preloaded by the daemon
so the first open is quick.

## Clipboard history

History is stored in `$XDG_DATA_HOME/clipman/history.db` (SQLite) with images in
`images/`; the daemon watches the Wayland clipboard and records text and images.

- `f` — start searching (focuses the search box); type to filter, `Esc` leaves
  search
- `j`/`k` or `Up`/`Down` — move selection
- `h`/`l` or `Tab` — switch All items / Text / Images
- `Enter` — copy the selected item to the clipboard
- `dd` — delete the selected item (first `d` asks for confirmation, second `d`
  deletes, `Esc` cancels)
- `Shift+D` twice — clear all history (asks for confirmation first)
- `Esc` — close the window (or clear the query if one is active)

## Network manager

Wi-Fi and Ethernet via `nmcli` and NetworkManager (D-Bus only where needed).

- `j`/`k` or arrows — move selection
- `h`/`l` or arrows — switch Wi-Fi / Ethernet tabs
- `Enter` — connect to the selected network or adapter
- `r` — rescan
- `w` — toggle Wi-Fi
- `a` — join a hidden Wi-Fi network (`Tab` cycles fields, `Space` changes
  security, `Ctrl+V` pastes, `Enter` connects, `Esc` cancels)
- `s` — share the connected network as a QR code
- `t` — toggle auto-connect
- `d` / `dd` — disconnect from the connected network (asks again to confirm)
- `Esc` — close the window

## Bluetooth manager

Talks to BlueZ (`bluetoothd`) directly over the system D-Bus, no `bluetoothctl`.
Needs `hardware.bluetooth.enable = true` on NixOS. Scanning runs only while the
window is open.

- `j`/`k` or arrows — move selection
- `Enter` — connect to the selected device (pairs it first if needed, then
  trusts and connects)
- `r` — restart scanning
- `b` — turn Bluetooth on or off
- `t` — toggle trusted (trusted devices may reconnect on their own)
- `d` / `dd` — disconnect the connected device (asks again to confirm)
- `f` / `ff` — forget a paired device (asks again to confirm)
- `y` / `n` — answer a pairing request (compare the shown code)
- `Esc` — close the window

Only confirm-style pairing is supported (headphones, speakers, mice, phones).
Devices that need a typed PIN or passkey must be paired with `bluetoothctl`.
Unnamed devices are hidden unless they are paired.

## OSD and notifications

- **OSD** (`src/osd/`): volume/microphone, brightness, power profile and charger
  changes, shown briefly at the bottom of the screen.
- **Notifications** (`src/notifications/`): serves
  `org.freedesktop.Notifications` on the session bus and draws toast windows at
  the top right, oldest against the edge. Up to four show at once and the rest
  wait for a free slot; a toast's time starts when it appears.
  - The pointer over a toast pauses its countdown bar. Click it to run the app's
    default action, or to dismiss it when there is none; right click dismisses.
  - Action buttons (up to four), the sender's `image-data` picture or image file,
    and the app name from its desktop entry are shown. The tags `b i u a img br`
    are stripped from the body.
  - Apps get `NotificationClosed` (expired, dismissed or closed by call) and
    `ActionInvoked`, sent to the app that owns the notification only.
  - Critical notifications stay until dismissed. `min-shell dnd` turns Do Not
    Disturb on or off; it hides what is up and holds back new toasts except
    critical ones.

## Screenshot

`min-shell shot` freezes every output, dims it and lets you drag a region.
Releasing the mouse starts annotating; `Enter` saves a PNG to
`~/Pictures/Screenshots`, copies it to the clipboard and sends a notification
with a thumbnail. `Esc` or a right click cancels, and so does running the
command again. Other windows, such as the launcher, stay up and show in the
capture. A selection stays on one output.

Annotating: drag on the selection to draw. The toolbar has Cancel, Undo/Redo, the
tools, colors, size, and Copy / Save / Done. Keys: `b` brush, `h` marker, `l` line,
`a` arrow (default), `r` rect, `f` box, `o` oval, `n` number, `x` pixelate;
`1`-`6` color, `[` `]` size, `u` / `Shift+u` undo / redo, `Enter` or `Space` done
(file and clipboard), `Ctrl+C` copy only, `Ctrl+S` save only, `Esc` cancel.
`Shift` while dragging snaps lines to 45° and shapes to squares. Pixelate hides
detail, not secrets: use a box for those.

Bind it in MangoWM:

    bind=NONE,Print,spawn,min-shell shot

## Build

    git init && git add .   # flakes only see tracked files
    nix build               # binary: ./result/bin/min-shell

Development: `nix develop`, then `cargo run -- daemon`. Needs Rust 1.100+.

Runtime tools: clipboard via `wl-clipboard-rs`, `grim` (screenshots on rotated outputs), `nmcli`, `wpctl`, `pactl`, `pw-dump`, and
`pipewire`/`pulseaudio`/`wireplumber` (added to `PATH` by the Nix wrapper).

## Libraries and backends

Rust crates (`Cargo.toml`):

- **gpui 0.3** + **gpui_platform 0.3** (wayland feature) — UI toolkit,
  windowing, layer-shell surfaces, rendering
- **futures 0.3** — async channels and executors (internal event loops)
- **zbus 5** — D-Bus client/server: `org.bluez` (Bluetooth manager and its
  pairing agent), `org.freedesktop.Notifications`
  (notifications), `org.kde.StatusNotifierWatcher` / StatusNotifierItem (tray
  host and menus), and `org.freedesktop.DBus.Properties` /
  `net.hadess.PowerProfiles` (power profile OSD)
- **wl-clipboard-rs 0.9** — Wayland clipboard watching and copying (text and
  images)
- **rusqlite 0.37** — clipboard history storage (SQLite, WAL mode)
- **freedesktop-desktop-entry 0.8** — `.desktop` application lookup for the
  launcher
- **freedesktop-icons 0.4** — icon theme lookup (desktop entries, notifications,
  tray)
- **image 0.25** — decoding tray icon pixel buffers for rendering
- **qrcode 0.14** — Wi-Fi share QR code generation
- **serde_json 1** — MangoWM IPC JSON messages
- **uuid 1** (v5) — stable per-monitor identifiers for the bar
- **libc 0.2** — OS-level helpers

System backends and external tools (invoked at runtime):

- **Wayland / wlroots layer shell** — windows for bar, launcher, clipboard,
  network, OSD and toasts; layer-shell options via `gpui::layer_shell`
- **MangoWM IPC** (`MANGO_INSTANCE_SIGNATURE` Unix socket) — tags, clients,
  monitors, tag switching
- **NetworkManager** via `nmcli` (plus D-Bus where needed) — Wi-Fi/Ethernet
  listing, connect, rescan, auto-connect, hidden networks, disconnect
- **PipeWire / WirePlumber** via `wpctl` — volume, mute, default device names,
  microphone state
- **PulseAudio** via `pactl subscribe` — audio change events for the OSD
- **StatusNotifierItem / D-Bus** — system tray hosting, activation and menus
- **BlueZ** (`org.bluez` on the D-Bus system bus) — Bluetooth adapter and
  device listing, discovery, pairing, connect, trust, forget
- **D-Bus session bus** — notification daemon name
  `org.freedesktop.Notifications`
- **D-Bus system bus** — `net.hadess.PowerProfiles` for the power-profile OSD
- **sysfs** — backlight (`/sys/class/backlight`) and power supply
  (`/sys/class/power_supply`) readings for the OSD
- **SQLite** — clipboard history at `$XDG_DATA_HOME/clipman/history.db`, images
  in `$XDG_DATA_HOME/clipman/images/`
- **Nix** — flakes build with `rust-overlay`; `patchelf`/`wrapProgram` set
  runtime library paths and tool `PATH`

## Source layout

- `src/main.rs` — CLI and daemon startup
- `src/ipc.rs` — Unix socket and shared window lifecycle
- `src/bar/` — bar drawing, MangoWM IPC, system stats, tray
  (StatusNotifierItem), tray menu
- `src/launcher/` — app search, `.desktop` parsing, icons, calculator
- `src/clipboard/` — clipboard daemon (`clip.rs`), SQLite store, history UI
- `src/network/` — NetworkManager backend (`nm.rs`) and network manager UI
- `src/bluetooth/` — BlueZ backend and pairing agent (`bt.rs`) and Bluetooth manager UI
  (reuses the network manager's widgets)
- `src/osd/` — OSD watcher and view (volume, brightness, power profile, charger)
- `src/notifications/` — D-Bus notification server (`notify.rs`), what is on screen (`mod.rs`), text helpers, toast view
- `src/screenshot/` — freeze through wlr-screencopy (`capture.rs`), selection overlay (`view.rs`), marks (`annotate.rs`), save, copy and notify (`save.rs`)
- `src/supervise.rs` — restart supervision for background workers
