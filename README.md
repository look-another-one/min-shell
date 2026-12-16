# custom-shell

One binary for the bar, launcher, clipboard history, network manager, OSD and notifications.

    custom-shell daemon     bar, OSD, notifications, clipboard history
    custom-shell launcher   open/close app launcher (needs the daemon)
    custom-shell clip       open/close clipboard history
    custom-shell net        open/close network manager (Wi-Fi, Ethernet; needs the daemon, uses nmcli)
    custom-shell clear      delete history

## Bar

Started by the daemon on every monitor. Needs `MANGO_INSTANCE_SIGNATURE` (set by MangoWM)
and a Nerd Font. Tray icons (StatusNotifierItem): left click activates, right click opens the menu. Only one
program can host the tray, so stop other bars.
Click a tag to view it, the Wi-Fi icon for the network manager,
the speaker to mute; scroll on the speaker to change volume.

## Build

    git init && git add .   # flakes only see tracked files
    nix build               # binary: ./result/bin/custom-shell

Development: `nix develop`, then `cargo run -- daemon`. Needs Rust 1.100+.

## MangoWM (~/.config/mango/config.conf, or wherever Home Manager generates it from)

    exec-once=/home/humenbeing/Projects/custom-shell/result/bin/custom-shell daemon
    bind=SUPER,d,spawn,/home/humenbeing/Projects/custom-shell/result/bin/custom-shell launcher
    bind=SUPER,v,spawn,/home/humenbeing/Projects/custom-shell/result/bin/custom-shell clip
    bind=SUPER,n,spawn,/home/humenbeing/Projects/custom-shell/result/bin/custom-shell net
