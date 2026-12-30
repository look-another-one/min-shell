//! MangoWM IPC: send one `watch` line, then read one JSON object per line.

use super::{Msg, icons::Icons};
use crate::supervise;
use futures::channel::mpsc::UnboundedSender;
use serde_json::Value;
use std::{
    error::Error,
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    thread,
};

#[derive(Clone, PartialEq)]
pub struct Monitor {
    pub name: String,
    /// Title of the focused window, empty if there is none.
    pub title: String,
    pub overview: bool,
    pub tags: Vec<Tag>,
}

#[derive(Clone, PartialEq)]
pub struct Tag {
    pub index: u64,
    pub active: bool,
    pub urgent: bool,
}

#[derive(Clone, PartialEq)]
pub struct Client {
    id: u64,
    pub appid: String,
    pub monitor: String,
    pub tags: Vec<u64>,
    pub icon: Option<PathBuf>,
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

fn array(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn monitor(v: &Value) -> Monitor {
    Monitor {
        name: text(&v["name"]),
        title: text(&v["active_client"]["title"]),
        // Mango reports the single tag 0 while the overview is open
        overview: array(&v["active_tags"])
            .iter()
            .any(|t| t.as_u64() == Some(0)),
        tags: array(&v["tags"])
            .iter()
            .map(|t| Tag {
                index: t["index"].as_u64().unwrap_or(0),
                active: t["is_active"] == true,
                urgent: t["is_urgent"] == true,
            })
            .collect(),
    }
}

fn clients(v: &Value, icons: &mut Icons) -> Vec<Client> {
    let mut list: Vec<Client> = array(&v["clients"])
        .iter()
        // a hidden scratchpad is not really on any tag
        .filter(|c| !(c["is_scratchpad"] == true && c["is_minimized"] == true))
        .map(|c| {
            let appid = text(&c["appid"]);
            Client {
                id: c["id"].as_u64().unwrap_or(0),
                icon: icons.get(&appid, c["pid"].as_u64().map(|p| p as u32)),
                appid,
                monitor: text(&c["monitor"]),
                tags: array(&c["tags"]).iter().filter_map(Value::as_u64).collect(),
            }
        })
        .collect();
    // oldest window first, so icons keep their places
    list.sort_by_key(|c| c.id);
    list
}

fn request(socket: &Path, command: &str) -> std::io::Result<BufReader<UnixStream>> {
    let mut stream = UnixStream::connect(socket)?;
    writeln!(stream, "{command}")?;
    Ok(BufReader::new(stream))
}

/// Calls `each` for every update until the compositor closes the stream.
fn watch(
    socket: &Path,
    command: &str,
    mut each: impl FnMut(Value) -> Result<(), Box<dyn Error>>,
) -> Result<(), Box<dyn Error>> {
    for line in request(socket, command)?.lines() {
        each(serde_json::from_str(&line?)?)?;
    }
    Ok(())
}

pub fn spawn(socket: PathBuf, tx: UnboundedSender<Msg>) {
    let (path, sender) = (socket.clone(), tx.clone());
    supervise::spawn("mango monitors", move || {
        watch(&path, "watch all-monitors", |v| {
            let list = array(&v["monitors"]).iter().map(monitor).collect();
            Ok(sender.unbounded_send(Msg::Monitors(list))?)
        })
    });
    supervise::spawn("mango clients", move || {
        let mut icons = Icons::new();
        watch(&socket, "watch all-clients", |v| {
            let list = clients(&v, &mut icons);
            Ok(tx.unbounded_send(Msg::Clients(list))?)
        })
    });
}

/// Shows `tag` on the named monitor.
pub fn view_tag(monitor: &str, tag: u64) {
    let Some(socket) = std::env::var_os("MANGO_INSTANCE_SIGNATURE") else {
        return;
    };
    let command = format!("dispatch viewcrossmon,{tag},{monitor}");
    thread::spawn(move || {
        let reply = request(Path::new(&socket), &command).and_then(|mut r| {
            let mut line = String::new();
            r.read_line(&mut line).map(|_| line)
        });
        match reply {
            Ok(line) if line.contains("error") => eprintln!("mango: {}", line.trim()),
            Err(e) => eprintln!("mango: {e}"),
            Ok(_) => {}
        }
    });
}
