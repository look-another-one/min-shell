mod clip;
mod store;
mod ui;

pub use ui::open_window as open;

/// Records history for as long as the daemon runs.
pub fn start() {
    std::thread::spawn(|| {
        if let Err(e) = clip::daemon() {
            eprintln!("clipboard: {e}");
        }
    });
}

pub fn clear() {
    store::clear(&store::open());
}
