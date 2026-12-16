mod clip;
mod store;
mod ui;

pub use ui::open_window as open;

/// Records history for as long as the daemon runs.
pub fn start() {
    crate::supervise::spawn("clipboard", clip::daemon);
}

pub fn clear() {
    store::clear(&store::open());
}
