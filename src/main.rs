mod bar;
mod bluetooth;
mod clipboard;
mod ipc;
mod launcher;
mod network;
mod notifications;
mod osd;
mod screenshot;
mod screentime;
mod supervise;

const USAGE: &str = "usage: min-shell <daemon|launcher|clip|net|bt|shot|time|dnd|clear>

  daemon    bar, OSD, notifications and clipboard history (start once per session)
  launcher  open or close the app launcher (needs the daemon)
  clip      open or close the clipboard history (needs the daemon)
  net       open or close the network manager (needs the daemon)
  bt        open or close the Bluetooth manager (needs the daemon)
  shot      screenshot and annotate a region of the frozen screen (needs the daemon)
  time      open or close screen time per app (needs the daemon)
  dnd       turn Do Not Disturb on or off (needs the daemon)
  clear     delete the clipboard history";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["daemon"] => daemon(),
        [window @ ("launcher" | "clip" | "net" | "bt" | "shot" | "time" | "dnd")] => ipc::send(window),
        ["clear"] => clipboard::clear(),
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    }
}

fn daemon() {
    // the socket doubles as the single-instance lock
    let listener = match ipc::listen() {
        Ok(Some(l)) => l,
        Ok(None) => return eprintln!("min-shell: daemon already running"),
        Err(e) => {
            eprintln!("min-shell: cannot bind socket: {e}");
            std::process::exit(1);
        }
    };
    gpui_platform::application()
        .with_quit_mode(gpui::QuitMode::Explicit) // stay alive with no windows
        .run(move |cx| {
            clipboard::start();
            screentime::start();
            ipc::serve(cx, listener);
            osd::start(cx);
            notifications::start(cx);
            bar::start(cx);
        });
}
