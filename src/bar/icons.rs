//! Finds the real icon of a window from its app id.

use crate::launcher::find_icon;
use freedesktop_desktop_entry::{Iter, default_paths, get_languages_from_env};
use std::{collections::HashMap, path::PathBuf};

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

    pub fn get(&mut self, appid: &str) -> Option<PathBuf> {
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
