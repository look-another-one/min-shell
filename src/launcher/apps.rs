use freedesktop_desktop_entry::{Iter, default_paths, get_languages_from_env};
use std::{
    collections::HashSet,
    os::unix::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
};

pub struct App {
    pub name: String,
    pub subtitle: String,
    pub icon: Option<PathBuf>,
    keywords: String,
    exec: Vec<String>,
    dir: Option<String>,
    terminal: bool,
}

pub fn find_icon(name: &str, theme: &str) -> Option<PathBuf> {
    if name.starts_with('/') {
        return Some(name.into()).filter(|p: &PathBuf| p.exists());
    }
    let path = freedesktop_icons::lookup(name)
        .with_theme(theme)
        .with_size(48)
        .with_cache()
        .find()?;
    // gpui cannot draw XPM
    path.extension().is_some_and(|e| e != "xpm").then_some(path)
}

pub fn load() -> Vec<App> {
    let locales = get_languages_from_env();
    let theme = freedesktop_icons::default_theme_gtk().unwrap_or_else(|| "hicolor".into());
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let desktop: Vec<&str> = desktop.split(':').collect();
    let listed = |list: &[&str]| list.iter().any(|d| desktop.contains(d));
    let mut seen = HashSet::new();
    let mut apps = Vec::new();

    for e in Iter::new(default_paths()).entries(Some(&locales)) {
        // first file wins, so ~/.local/share overrides system entries
        if !seen.insert(e.appid.clone())
            || e.desktop_entry("Type") != Some("Application")
            || e.no_display()
            || e.hidden()
            || e.only_show_in().is_some_and(|l| !listed(&l))
            || e.not_show_in().is_some_and(|l| listed(&l))
        {
            continue;
        }
        let (Some(name), Ok(exec)) = (e.name(&locales), e.parse_exec()) else {
            continue;
        };
        let subtitle = e
            .generic_name(&locales)
            .map(|s| s.into_owned())
            .or_else(|| e.desktop_entry("Comment").map(Into::into))
            .unwrap_or_else(|| "Application".into());
        let keywords = format!(
            "{subtitle} {} {}",
            e.desktop_entry("Keywords").unwrap_or(""),
            e.appid
        )
        .to_lowercase();
        let icon = e
            .icon()
            .and_then(|i| find_icon(i, &theme))
            .or_else(|| find_icon("application-x-executable", &theme));

        apps.push(App {
            name: name.into_owned(),
            subtitle,
            icon,
            keywords,
            // drop field codes such as %u and %F
            exec: exec
                .into_iter()
                .filter(|a| !(a.len() == 2 && a.starts_with('%')))
                .collect(),
            dir: e.path().map(Into::into),
            terminal: e.terminal(),
        });
    }
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps
}

/// Indices of matching apps: name prefix, then name, then keywords.
pub fn search(apps: &[App], query: &str) -> Vec<usize> {
    let q = query.to_lowercase();
    let mut hits: Vec<(u8, usize)> = apps
        .iter()
        .enumerate()
        .filter_map(|(i, a)| {
            let name = a.name.to_lowercase();
            let rank = if name.starts_with(&q) {
                0
            } else if name.contains(&q) {
                1
            } else if a.keywords.contains(&q) {
                2
            } else {
                return None;
            };
            Some((rank, i))
        })
        .collect();
    hits.sort();
    hits.into_iter().map(|(_, i)| i).collect()
}

pub fn copy(text: &str) -> std::io::Result<()> {
    // wl-copy stays alive to serve the clipboard after we quit
    Command::new(option_env!("WL_COPY").unwrap_or("wl-copy"))
        .args(["--", text])
        .process_group(0)
        .spawn()
        .map(reap)
}

/// Waits in the background so exited children do not stay around as zombies.
fn reap(mut child: std::process::Child) {
    std::thread::spawn(move || child.wait());
}

pub fn launch(app: &App) -> std::io::Result<()> {
    let mut args = app.exec.clone();
    if app.terminal {
        let term = std::env::var("TERMINAL").unwrap_or_else(|_| "kitty".into());
        args.splice(0..0, [term, "-e".into()]);
    }
    let Some((program, rest)) = args.split_first() else {
        return Ok(());
    };
    let mut cmd = Command::new(program);
    cmd.args(rest)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    if let Some(dir) = &app.dir {
        cmd.current_dir(dir);
    }
    cmd.spawn().map(reap)
}
