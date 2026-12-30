//! Per-app screen time: a tracker in the daemon and a small window to read it.

mod track;
mod view;

pub use track::start;
pub use view::open;

use rusqlite::Connection;
use std::{env, error::Error, fs, os::unix::fs::DirBuilderExt, path::PathBuf, time::Duration};

fn open_db() -> Result<Connection, Box<dyn Error>> {
    let dir = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| {
            PathBuf::from(env::var_os("HOME").expect("HOME unset")).join(".local/share")
        })
        .join("min-shell");
    // 0700: usage history is private
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)?;
    let db = Connection::open(dir.join("screentime.db"))?;
    db.busy_timeout(Duration::from_secs(2))?;
    db.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE IF NOT EXISTS usage(day TEXT, app TEXT, secs INTEGER, PRIMARY KEY(day, app));",
    )?;
    Ok(db)
}

/// (app, seconds) over the last `days` days including today, longest first.
fn totals(days: u32) -> Result<Vec<(String, i64)>, Box<dyn Error>> {
    let db = open_db()?;
    let mut query = db.prepare(
        "SELECT app, SUM(secs) AS total FROM usage
         WHERE day >= date('now', 'localtime', ?1)
         GROUP BY app ORDER BY total DESC",
    )?;
    let since = format!("-{} days", days.saturating_sub(1));
    let rows = query
        .query_map([since], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}
