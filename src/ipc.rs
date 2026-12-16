//! The daemon owns every window; other invocations ask for one over a socket.

use crate::{clipboard, launcher, network};
use gpui::{AnyWindowHandle, App, AppContext};
use std::{
    cell::RefCell,
    io::{self, Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
};

fn socket() -> PathBuf {
    PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").expect("XDG_RUNTIME_DIR unset"))
        .join("custom-shell.sock")
}

/// Asks the running daemon to open (or close) a window.
pub fn send(command: &str) {
    let sent = UnixStream::connect(socket()).and_then(|mut s| s.write_all(command.as_bytes()));
    if sent.is_err() {
        eprintln!("custom-shell: daemon not running, start `custom-shell daemon`");
        std::process::exit(1);
    }
}

/// None if a daemon is already listening.
pub fn listen() -> Option<UnixListener> {
    if UnixStream::connect(socket()).is_ok() {
        return None;
    }
    std::fs::remove_file(socket()).ok();
    Some(UnixListener::bind(socket()).expect("bind socket"))
}

pub fn serve(cx: &mut App, listener: UnixListener) {
    let listener = Arc::new(listener);
    let first = cx.background_spawn(async { Arc::new(launcher::load()) });
    cx.spawn(async move |cx| {
        let apps = Rc::new(RefCell::new(first.await));
        cx.update(|cx| launcher::preload_icons(&apps.borrow(), cx));
        let mut open: Option<(String, AnyWindowHandle)> = None;
        loop {
            let l = listener.clone();
            let request = cx
                .background_spawn(async move {
                    let mut command = String::new();
                    l.accept()?.0.read_to_string(&mut command)?;
                    io::Result::Ok(command)
                })
                .await;
            let Ok(command) = request else { break };
            // empty: another daemon checking whether we are alive
            if command.is_empty() {
                continue;
            }

            // close whatever is up; asking for the same window again only closes it
            let closed = open.take().and_then(|(name, w)| {
                cx.update(|cx| w.update(cx, |_, window, _| window.remove_window()))
                    .ok()
                    .map(|()| name)
            });
            if closed.as_ref() == Some(&command) {
                continue;
            }

            let window: gpui::Result<AnyWindowHandle> = match command.as_str() {
                "launcher" => {
                    let list = apps.borrow().clone();
                    cx.update(|cx| launcher::open(list, cx))
                        .await
                        .map(Into::into)
                }
                "clip" => cx.update(clipboard::open).await.map(Into::into),
                "net" => cx.update(network::open).await.map(Into::into),
                _ => continue,
            };
            match window {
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
