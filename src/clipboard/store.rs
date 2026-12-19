use rusqlite::{Connection, params};
use std::{
    env, fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

pub struct Item {
    pub id: i64,
    pub mime: String,
    /// Text content, or the file name of an image
    pub body: String,
    pub time: i64,
}

impl Item {
    pub fn is_image(&self) -> bool {
        self.mime.starts_with("image/")
    }
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

pub fn data_dir() -> PathBuf {
    env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| {
            PathBuf::from(env::var_os("HOME").expect("HOME unset")).join(".local/share")
        })
        .join("clipman") // old name kept so existing history carries over
}

pub fn image_path(name: &str) -> PathBuf {
    data_dir().join("images").join(name)
}

pub fn open() -> Result<Connection, Box<dyn std::error::Error>> {
    use std::os::unix::fs::DirBuilderExt;
    // 0700: clipboard history is private
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(data_dir().join("images"))?;
    let db = Connection::open(data_dir().join("history.db"))?;
    db.busy_timeout(std::time::Duration::from_secs(2)).ok();
    db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA secure_delete=ON;
        CREATE TABLE IF NOT EXISTS items(id INTEGER PRIMARY KEY, hash TEXT UNIQUE, mime TEXT, body TEXT, time INTEGER);")?;
    Ok(db)
}

pub fn add(db: &Connection, mime: &str, data: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
    let mut h = DefaultHasher::new();
    (mime, data).hash(&mut h);
    let hash = format!("{:016x}", h.finish());
    let body = if let Some(ext) = mime.strip_prefix("image/") {
        let name = format!("{hash}.{ext}");
        fs::write(image_path(&name), data)?;
        name
    } else {
        String::from_utf8_lossy(data).into_owned()
    };
    db.execute(
        "INSERT INTO items(hash, mime, body, time) VALUES(?1, ?2, ?3, ?4)
        ON CONFLICT(hash) DO UPDATE SET time = ?4",
        params![hash, mime, body, now()],
    )?;
    Ok(())
}

fn row(r: &rusqlite::Row) -> rusqlite::Result<Item> {
    Ok(Item {
        id: r.get(0)?,
        mime: r.get(1)?,
        body: r.get(2)?,
        time: r.get(3)?,
    })
}

pub fn all(db: &Connection) -> rusqlite::Result<Vec<Item>> {
    db.prepare("SELECT id, mime, body, time FROM items ORDER BY time DESC, id DESC")?
        .query_map([], row)?
        .collect()
}

pub fn get(db: &Connection, id: i64) -> rusqlite::Result<Item> {
    db.query_row(
        "SELECT id, mime, body, time FROM items WHERE id = ?1",
        [id],
        row,
    )
}

pub fn touch(db: &Connection, id: i64) -> rusqlite::Result<usize> {
    db.execute(
        "UPDATE items SET time = ?1 WHERE id = ?2",
        params![now(), id],
    )
}

pub fn delete(db: &Connection, id: i64) {
    if let Ok(item) = get(db, id) {
        if item.is_image() {
            fs::remove_file(image_path(&item.body)).ok();
        }
        if let Err(e) = db.execute("DELETE FROM items WHERE id = ?1", [id]) {
            eprintln!("clipboard: delete failed: {e}");
        }
    }
}

pub fn clear(db: &Connection) {
    if let Err(e) =
        db.execute_batch("DELETE FROM items; VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")
    {
        eprintln!("clipboard: clear failed: {e}");
    }
    fs::remove_dir_all(data_dir().join("images")).ok();
    fs::create_dir_all(data_dir().join("images")).ok();
}
