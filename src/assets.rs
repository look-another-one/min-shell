//! SVG icons built into the binary (Material Design Icons, see icons/LICENSE).

use gpui::{AssetSource, Result, SharedString};
use std::borrow::Cow;

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        &[$((concat!("icons/", $name, ".svg"), include_bytes!(concat!("icons/", $name, ".svg")))),*]
    };
}

const ICONS: &[(&str, &[u8])] = icons![
    "battery",
    "battery-charging",
    "bell",
    "bluetooth",
    "bluetooth-off",
    "brightness-6",
    "cpu-64-bit",
    "ethernet",
    "flash",
    "leaf",
    "memory",
    "microphone",
    "microphone-off",
    "monitor-share",
    "power-plug",
    "scale-balance",
    "thermometer",
    "video",
    "view-grid",
    "volume-high",
    "volume-off",
    "wifi",
    "wifi-off",
];

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let found = ICONS.iter().find(|icon| icon.0 == path);
        Ok(found.map(|icon| Cow::Borrowed(icon.1)))
    }

    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(ICONS.iter().map(|icon| icon.0.into()).collect())
    }
}
