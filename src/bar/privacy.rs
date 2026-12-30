//! Who is capturing: `pw-dump --monitor` prints the PipeWire graph, then every change to it.
//! A capture counts while a link feeds it.

use super::Msg;
use crate::supervise;
use futures::channel::mpsc::UnboundedSender;
use serde_json::{Deserializer, Value};
use std::{
    collections::HashMap,
    error::Error,
    io::BufReader,
    process::{Command, Stdio},
};

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Privacy {
    pub mic: bool,
    pub mic_muted: bool,
    pub camera: bool,
    pub screen: bool,
}

#[derive(Default)]
struct Node {
    class: String,
    /// The xdg-desktop-portal-wlr screen cast stream.
    screencast: bool,
    /// Filters, loopbacks, level meters and speaker monitors are not someone listening.
    internal: bool,
    /// Reported by PipeWire in `info.params.Props[].mute`.
    muted: bool,
    stopped: bool,
}

#[derive(Default)]
struct Graph {
    nodes: HashMap<u64, Node>,
    /// link id -> (source node, consumer node)
    links: HashMap<u64, (u64, u64)>,
}

/// PipeWire writes flags both as booleans and as strings.
fn truthy(v: &Value) -> bool {
    *v == true || *v == "true" || *v == "1"
}

fn muted(params: &Value) -> Option<bool> {
    params["Props"]
        .as_array()?
        .iter()
        .find_map(|p| p["mute"].as_bool())
}

fn node(props: &Value) -> Node {
    let screencast = ["media.name", "node.name"]
        .iter()
        .any(|k| props[*k].as_str().is_some_and(|n| n.starts_with("xdpw-stream")));
    Node {
        class: props["media.class"].as_str().unwrap_or_default().to_string(),
        screencast,
        internal: !props["node.link-group"].is_null()
            || ["node.passive", "stream.capture.sink", "stream.monitor"]
                .iter()
                .any(|k| truthy(&props[*k])),
        muted: false,
        stopped: false,
    }
}

impl Graph {
    fn apply(&mut self, object: &Value) {
        let Some(id) = object["id"].as_u64() else {
            return;
        };
        let info = &object["info"];
        // a removed object is printed as {"id": N, "info": null}
        if object.get("info").is_some_and(Value::is_null) {
            self.nodes.remove(&id);
            self.links.remove(&id);
            return;
        }
        match object["type"].as_str() {
            Some("PipeWire:Interface:Node") => {
                let entry = self.nodes.entry(id).or_default();
                if info["props"].is_object() {
                    let updated = node(&info["props"]);
                    entry.class = updated.class;
                    entry.screencast = updated.screencast;
                    entry.internal = updated.internal;
                }
                // an idle or suspended stream moves no audio, even while linked
                if let Some(state) = info["state"].as_str() {
                    entry.stopped = matches!(state, "idle" | "suspended");
                }
                if let Some(m) = muted(&info["params"]) {
                    entry.muted = m;
                }
            }
            Some("PipeWire:Interface:Link") => {
                if let (Some(from), Some(to)) = (
                    info["output-node-id"].as_u64(),
                    info["input-node-id"].as_u64(),
                ) {
                    self.links.insert(id, (from, to));
                }
            }
            _ => {}
        }
    }

    fn privacy(&self) -> Privacy {
        let mut p = Privacy::default();
        let mut mic_unmuted = false;
        for (from, to) in self.links.values() {
            let (Some(source), Some(consumer)) = (self.nodes.get(from), self.nodes.get(to)) else {
                continue;
            };
            // a screen cast is a video source too, so it is checked before the camera
            if source.screencast || consumer.screencast {
                p.screen = true;
                continue;
            }
            match consumer.class.as_str() {
                "Stream/Input/Audio" if !consumer.internal && !consumer.stopped => {
                    p.mic = true;
                    if !source.muted {
                        mic_unmuted = true;
                    }
                }
                "Stream/Input/Video" if source.class == "Video/Source" => p.camera = true,
                _ => {}
            }
        }
        p.mic_muted = p.mic && !mic_unmuted;
        p
    }
}

fn watch(tx: &UnboundedSender<Msg>) -> Result<(), Box<dyn Error>> {
    let mut child = Command::new("pw-dump")
        .arg("--monitor")
        .stdout(Stdio::piped())
        .spawn()?;
    let out = child.stdout.take().ok_or("pw-dump has no stdout")?;

    let mut graph = Graph::default();
    let mut last = Privacy::default();
    let mut result: Result<(), Box<dyn Error>> = Ok(());
    // the output is one JSON array after another
    for batch in Deserializer::from_reader(BufReader::new(out)).into_iter::<Vec<Value>>() {
        let batch = match batch {
            Ok(b) => b,
            Err(e) => {
                result = Err(e.into());
                break;
            }
        };
        for object in &batch {
            graph.apply(object);
        }
        let now = graph.privacy();
        if now != last {
            last = now;
            if tx.unbounded_send(Msg::Privacy(now)).is_err() {
                break;
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    // nothing is known until the restart, so do not leave an icon lit
    let _ = tx.unbounded_send(Msg::Privacy(Privacy::default()));
    result
}

pub fn spawn(tx: UnboundedSender<Msg>) {
    supervise::spawn("privacy", move || watch(&tx));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn graph(source: Value, consumer: Value) -> Graph {
        let mut g = Graph::default();
        for (id, props) in [(1, source), (2, consumer)] {
            g.apply(&json!({"id": id, "type": "PipeWire:Interface:Node", "info": {"props": props}}));
        }
        g.apply(&json!({"id": 3, "type": "PipeWire:Interface:Link",
            "info": {"output-node-id": 1, "input-node-id": 2}}));
        g
    }

    #[test]
    fn suspended_stream_does_not_light_the_microphone() {
        let mut g = graph(
            json!({"media.class": "Audio/Source"}),
            json!({"media.class": "Stream/Input/Audio"}),
        );
        g.apply(&json!({"id": 2, "type": "PipeWire:Interface:Node", "info": {"state": "suspended"}}));
        assert!(!g.privacy().mic);
        g.apply(&json!({"id": 2, "type": "PipeWire:Interface:Node", "info": {"state": "running"}}));
        assert!(g.privacy().mic);
    }

    #[test]
    fn microphone_until_the_link_goes() {
        let mut g = graph(
            json!({"media.class": "Audio/Source"}),
            json!({"media.class": "Stream/Input/Audio"}),
        );
        assert!(g.privacy().mic);
        g.apply(&json!({"id": 3, "info": null}));
        assert_eq!(g.privacy(), Privacy::default());
    }

    #[test]
    fn muted_microphone_reports_muted() {
        let mut g = graph(
            json!({"media.class": "Audio/Source"}),
            json!({"media.class": "Stream/Input/Audio"}),
        );
        assert!(g.privacy().mic && !g.privacy().mic_muted);
        // params-only update keeps the node class while updating mute
        g.apply(&json!({
            "id": 1,
            "type": "PipeWire:Interface:Node",
            "info": {"params": {"Props": [{"mute": true}]}}
        }));
        assert!(g.privacy().mic && g.privacy().mic_muted);
        // props-only update keeps the mute state
        g.apply(&json!({
            "id": 1,
            "type": "PipeWire:Interface:Node",
            "info": {"props": {"media.class": "Audio/Source"}}
        }));
        assert!(g.privacy().mic && g.privacy().mic_muted);
    }

    #[test]
    fn speaker_monitor_is_not_the_microphone() {
        let g = graph(
            json!({"media.class": "Audio/Sink"}),
            json!({"media.class": "Stream/Input/Audio", "stream.capture.sink": true}),
        );
        assert_eq!(g.privacy(), Privacy::default());
    }

    #[test]
    fn screen_cast_is_not_a_camera() {
        let g = graph(
            json!({"media.class": "Video/Source", "media.name": "xdpw-stream-abc"}),
            json!({"media.class": "Stream/Input/Video"}),
        );
        let p = g.privacy();
        assert!(p.screen && !p.camera);
    }
}
