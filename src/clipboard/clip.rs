use super::store;
use std::io::Read;
use wl_clipboard_rs::{
    copy,
    paste::Seat,
    watch::{ClipboardEvent, ClipboardType, Watcher},
};

const LIMIT: u64 = 20 * 1024 * 1024;

pub fn daemon() -> Result<(), Box<dyn std::error::Error>> {
    let db = store::open()?;
    let mut watcher = Watcher::new(ClipboardType::Regular, Seat::Unspecified)?;
    while let Some(event) = watcher.next_event()? {
        let ClipboardEvent::Changed {
            mime_types,
            mut offer,
            ..
        } = event
        else {
            continue;
        };
        let has = |m: &str| mime_types.iter().any(|x| x == m);
        // set by password managers
        if has("x-kde-passwordManagerHint") {
            continue;
        }
        let Some(mime) = [
            "image/png",
            "image/jpeg",
            "text/plain;charset=utf-8",
            "text/plain",
            "UTF8_STRING",
        ]
        .into_iter()
        .find(|m| has(m)) else {
            continue;
        };
        let mut data = Vec::new();
        let read = offer
            .receive(mime)
            .map(|pipe| pipe.take(LIMIT + 1).read_to_end(&mut data));
        if !matches!(read, Ok(Ok(n)) if n > 0 && n as u64 <= LIMIT) {
            continue;
        }
        let kind = if mime.starts_with("image/") {
            mime
        } else {
            "text/plain"
        };
        if let Err(e) = store::add(&db, kind, &data) {
            eprintln!("clipboard: {e}")
        }
    }
    Ok(())
}

/// Copies the item and moves it to the top. The resident daemon keeps serving it.
pub fn put(id: i64) -> Result<(), Box<dyn std::error::Error>> {
    let db = store::open()?;
    let item = store::get(&db, id)?;
    let (data, mime) = if item.is_image() {
        (
            std::fs::read(store::image_path(&item.body))?,
            copy::MimeType::Specific(item.mime),
        )
    } else {
        (item.body.into_bytes(), copy::MimeType::Text)
    };
    let opts = copy::Options::new();
    opts.copy(copy::Source::Bytes(data.into()), mime)?;
    store::touch(&db, id)?;
    Ok(())
}
