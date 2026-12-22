//! Saves the selection, copies it to the clipboard and tells the user.
use image::{
    DynamicImage, ExtendedColorType, ImageEncoder, RgbaImage,
    codecs::png::{CompressionType, FilterType, PngEncoder},
};
use std::os::unix::process::CommandExt;
use std::{
    collections::HashMap,
    error::Error,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
};
use zbus::zvariant::Value;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Where a finished screenshot goes.
#[derive(Clone, Copy, PartialEq)]
pub enum Output {
    /// The file and the clipboard.
    Done,
    Copy,
    Save,
}

/// Works in the background: the overlay is already gone.
pub fn spawn(image: RgbaImage, output: Output) {
    thread::spawn(move || match run(image, output) {
        Ok(Some(path)) => {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            notify("Screenshot saved", &name, Some(&path));
        }
        Ok(None) => notify("Screenshot copied", "", None),
        Err(e) => {
            eprintln!("screenshot: {e}");
            notify("Screenshot failed", &e.to_string(), None);
        }
    });
}

pub fn failed(reason: &str) {
    let reason = reason.to_string();
    thread::spawn(move || notify("Screenshot failed", &reason, None));
}

fn run(image: RgbaImage, output: Output) -> Result<Option<PathBuf>> {
    // a screen has no transparency, so leave alpha out; one fixed filter is much
    // quicker than trying them all on every row
    let image = DynamicImage::ImageRgba8(image).into_rgb8();
    let mut png = Vec::new();
    PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::Up).write_image(
        image.as_raw(),
        image.width(),
        image.height(),
        ExtendedColorType::Rgb8,
    )?;

    let mut saved = None;
    if output != Output::Copy {
        let home = std::env::var_os("HOME").ok_or("HOME unset")?;
        let dir = PathBuf::from(home).join("Pictures/Screenshots");
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(format!("{}.png", stamp()));
        std::fs::write(&path, &png)?;
        saved = Some(path);
    }
    match output {
        Output::Save => {}
        // nothing else was asked of a copy, so its failure is the screenshot's
        Output::Copy => copy(&png)?,
        // the file is saved, so a failed copy is not a failed screenshot
        Output::Done => {
            if let Err(e) = copy(&png) {
                eprintln!("screenshot: wl-copy: {e}");
            }
        }
    }
    Ok(saved)
}

/// Local time as a file name: 2026-12-18_14-03-22.
fn stamp() -> String {
    // SAFETY: localtime_r only writes to `tm`, and an all-zero `tm` is valid
    let tm = unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut tm);
        tm
    };
    format!(
        "{:04}-{:02}-{:02}_{:02}-{:02}-{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    )
}

fn copy(png: &[u8]) -> io::Result<()> {
    // wl-copy stays alive to serve the clipboard after we are done
    let mut child = Command::new(option_env!("WL_COPY").unwrap_or("wl-copy"))
        .args(["--type", "image/png"])
        .stdin(Stdio::piped())
        .process_group(0)
        .spawn()?;
    child.stdin.take().expect("stdin is piped").write_all(png)?;
    if child.wait()?.success() {
        Ok(())
    } else {
        Err(io::Error::other("wl-copy failed"))
    }
}

/// Goes through D-Bus, so it reaches our own server or whichever one is running.
fn notify(summary: &str, body: &str, image: Option<&Path>) {
    if let Err(e) = send(summary, body, image) {
        eprintln!("screenshot: notification: {e}");
    }
}

fn send(summary: &str, body: &str, image: Option<&Path>) -> Result<()> {
    let mut hints: HashMap<&str, Value> = HashMap::new();
    if let Some(path) = image {
        // shown as the thumbnail in the toast
        hints.insert(
            "image-path",
            Value::from(path.to_string_lossy().into_owned()),
        );
    }
    zbus::blocking::Connection::session()?.call_method(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        Some("org.freedesktop.Notifications"),
        "Notify",
        &(
            "Screenshot",
            0u32,
            "",
            summary,
            body,
            Vec::<&str>::new(),
            hints,
            5000i32,
        ),
    )?;
    Ok(())
}
