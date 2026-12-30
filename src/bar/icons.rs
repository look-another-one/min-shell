//! Finds the real icon of a window from its app id.

use crate::launcher::find_icon;
use freedesktop_desktop_entry::{Iter, default_paths, get_languages_from_env};
use std::{
    collections::HashMap,
    env,
    ffi::OsStr,
    fs,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};

pub struct Icons {
    theme: String,
    /// lowercase desktop file id or StartupWMClass -> `Icon=` value
    names: HashMap<String, String>,
    cache: HashMap<String, Option<PathBuf>>,
}

impl Icons {
    pub fn new() -> Self {
        Self {
            theme: freedesktop_icons::default_theme_gtk().unwrap_or_else(|| "hicolor".into()),
            names: desktop_names(),
            cache: HashMap::new(),
        }
    }

    pub fn get(&mut self, appid: &str, pid: Option<u32>) -> Option<PathBuf> {
        if let Some(icon) = self.cache.get(appid) {
            return icon.clone();
        }
        let key = appid.to_lowercase();
        // unknown app id: it may have been installed after we started
        if !self.names.contains_key(&key) {
            self.names = desktop_names();
        }
        let find = |name: &str| find_icon(name, &self.theme);
        let icon = self
            .names
            .get(&key)
            .and_then(|name| find(name))
            .or_else(|| find(appid))
            .or_else(|| find(&key))
            // `nix shell` apps: their share/ is not in our XDG_DATA_DIRS
            .or_else(|| store_icon(&key, pid?))
            .or_else(|| find("application-x-executable"));
        self.cache.insert(appid.to_string(), icon.clone());
        icon
    }
}

fn desktop_names() -> HashMap<String, String> {
    let locales = get_languages_from_env();
    let mut ids = HashMap::new();
    let mut classes = HashMap::new();
    // hidden entries are kept on purpose: their windows still need an icon
    for e in Iter::new(default_paths()).entries(Some(&locales)) {
        let Some(icon) = e.icon() else { continue };
        // the first file wins, so ~/.local/share overrides system entries
        ids.entry(e.appid.to_lowercase())
            .or_insert_with(|| icon.to_string());
        if let Some(class) = e.startup_wm_class() {
            classes
                .entry(class.to_lowercase())
                .or_insert_with(|| icon.to_string());
        }
    }
    // a file id match beats a StartupWMClass match
    classes.extend(ids);
    classes
}

/// Looks next to the store packages on the running process's PATH.
fn store_icon(appid: &str, pid: u32) -> Option<PathBuf> {
    let environ = fs::read(format!("/proc/{pid}/environ")).unwrap_or_default();
    let path = environ
        .split(|&b| b == 0)
        .find_map(|var| var.strip_prefix(b"PATH="))
        .unwrap_or_default();
    let exe = fs::read_link(format!("/proc/{pid}/exe")).ok();
    let shares: Vec<PathBuf> = exe
        .as_deref()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .into_iter()
        .chain(env::split_paths(OsStr::from_bytes(path)))
        .filter(|bin| bin.starts_with("/nix/store"))
        .filter_map(|bin| Some(bin.parent()?.join("share")))
        .collect();

    let locales = get_languages_from_env();
    let apps: Vec<PathBuf> = shares.iter().map(|s| s.join("applications")).collect();
    let name = Iter::new(apps.into_iter())
        .entries(Some(&locales))
        .find(|e| {
            e.appid.eq_ignore_ascii_case(appid)
                || e.startup_wm_class()
                    .is_some_and(|c| c.eq_ignore_ascii_case(appid))
        })
        .and_then(|e| e.icon().map(str::to_string))
        .unwrap_or_else(|| appid.to_string());
    if name.starts_with('/') {
        return Some(PathBuf::from(name)).filter(|p| p.exists());
    }

    let dirs = [
        "icons/hicolor/scalable/apps",
        "icons/hicolor/256x256/apps",
        "icons/hicolor/128x128/apps",
        "icons/hicolor/64x64/apps",
        "icons/hicolor/48x48/apps",
        "pixmaps",
    ];
    shares.iter().find_map(|share| {
        dirs.iter()
            .flat_map(|d| ["svg", "png"].map(|ext| share.join(d).join(format!("{name}.{ext}"))))
            .find(|p| p.exists())
    })
}
