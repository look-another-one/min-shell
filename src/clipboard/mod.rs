mod clip;
mod store;
mod view;

pub use view::open_window as open;

/// Records history for as long as the daemon runs.
pub fn start() {
    crate::supervise::spawn("clipboard", clip::daemon);
}

pub fn clear() {
    match store::open() {
        Ok(db) => store::clear(&db),
        Err(e) => {
            eprintln!("min-shell: {e}");
            std::process::exit(1);
        }
    }
}
