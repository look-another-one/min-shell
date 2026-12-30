//! The daemon owns every window; other invocations ask for one over a socket.

use crate::{bluetooth, clipboard, launcher, network, notifications, screenshot};
use gpui::{AnyWindowHandle, App, AppContext};
use std::{
    cell::RefCell,
    io::{self, Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::Duration,
};

fn socket() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        // SAFETY: getuid has no preconditions and cannot fail
        .unwrap_or_else(|| PathBuf::from(format!("/run/user/{}", unsafe { libc::getuid() })))
        .join("min-shell.sock")
}

/// Asks the running daemon to open (or close) a window.
pub fn send(command: &str) {
    let sent = UnixStream::connect(socket()).and_then(|mut s| s.write_all(command.as_bytes()));
    if sent.is_err() {
        eprintln!("min-shell: daemon not running, start `min-shell daemon`");
        std::process::exit(1);
    }
}

/// Ok(None) if a daemon is already listening.
pub fn listen() -> io::Result<Option<UnixListener>> {
    if UnixStream::connect(socket()).is_ok() {
        return Ok(None);
    }
    std::fs::remove_file(socket()).ok();
    UnixListener::bind(socket()).map(Some)
}

/// One window, as the list every command answers with.
fn one<V: 'static>(
    window: gpui::Result<gpui::WindowHandle<V>>,
) -> Result<Vec<AnyWindowHandle>, String> {
    window.map(|w| vec![w.into()]).map_err(|e| e.to_string())
}

pub fn serve(cx: &mut App, listener: UnixListener) {
    let listener = Arc::new(listener);
    let first = cx.background_spawn(async { Arc::new(launcher::load()) });
    cx.spawn(async move |cx| {
        let apps = Rc::new(RefCell::new(first.await));
        cx.update(|cx| launcher::preload_icons(&apps.borrow(), cx));
        let mut open: Option<(String, Vec<AnyWindowHandle>)> = None;
        // the screenshot overlay is kept apart, so it can capture the window in `open`
        let mut shot: Vec<AnyWindowHandle> = Vec::new();
        loop {
            let l = listener.clone();
            let request = cx
                .background_spawn(async move {
                    let mut command = String::new();
                    let (stream, _) = l.accept()?;
                    // a stuck or noisy client must not stall or end the accept loop
                    stream.set_read_timeout(Some(Duration::from_secs(1)))?;
                    if stream.take(64).read_to_string(&mut command).is_err() {
                        command.clear();
                    }
                    io::Result::Ok(command)
                })
                .await;
            let Ok(command) = request else { break };
            // empty: another daemon checking whether we are alive
            if command.is_empty() {
                continue;
            }

            if command == "dnd" {
                notifications::dnd();
                continue;
            }

            if command == "shot" {
                // other windows stay up and appear in the capture;
                // asking again cancels (windows already dismissed fail to close)
                let mut cancelled = false;
                for w in shot.drain(..) {
                    cancelled |= cx
                        .update(|cx| w.update(cx, |_, window, _| window.remove_window()))
                        .is_ok();
                }
                if !cancelled {
                    match screenshot::open(cx).await {
                        Ok(w) => shot = w,
                        Err(e) => eprintln!("cannot open {command}: {e}"),
                    }
                }
                continue;
            }

            // close whatever is up; asking for the same window again only closes it
            let closed = open.take().and_then(|(name, windows)| {
                // a window the user already dismissed cannot be closed again
                let mut any = false;
                for w in windows {
                    any |= cx
                        .update(|cx| w.update(cx, |_, window, _| window.remove_window()))
                        .is_ok();
                }
                any.then_some(name)
            });
            if closed.as_ref() == Some(&command) {
                continue;
            }

            let windows = match command.as_str() {
                "launcher" => {
                    let list = apps.borrow().clone();
                    one(cx.update(|cx| launcher::open(list, cx)).await)
                }
                "clip" => one(cx.update(clipboard::open).await),
                "net" => one(cx.update(network::open).await),
                "bt" => one(cx.update(bluetooth::open).await),
                _ => continue,
            };
            match windows {
                Ok(w) => open = Some((command.clone(), w)),
                Err(e) => eprintln!("cannot open {command}: {e}"),
            }

            // rescan after opening, so newly installed apps show up next time
            if command == "launcher" {
                let apps = apps.clone();
                cx.spawn(async move |cx| {
                    let new = cx
                        .background_spawn(async { Arc::new(launcher::load()) })
                        .await;
                    cx.update(|cx| launcher::preload_icons(&new, cx));
                    *apps.borrow_mut() = new;
                })
                .detach();
            }
        }
    })
    .detach();
}
