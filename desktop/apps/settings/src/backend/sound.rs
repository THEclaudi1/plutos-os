//! Settings' Sound page: the volume, the output and input in use, each app's
//! volume, the microphone level meter and the alert previews.
//!
//! Sound is reached through [`SoundPort`] (`wpctl`, `pw-dump`, `pw-record` and
//! `pw-play`, each run with fixed arguments and never through a shell; a fake
//! in unit tests). The page names a device or an app only by the node number
//! the latest list gave, and every call that takes one checks it against that
//! list. The page polls [`Sound::list`] every 2 seconds while it is open (no
//! `pipewire-rs`, spec 16); it sends a volume only when the person moves the
//! slider, so a change made elsewhere never comes back as an echo.
//!
//! The microphone test records 8 kHz mono and keeps nothing: every 100 ms it
//! takes what has arrived, turns it into one peak level (0 to 100) and drops
//! the samples. It stops by itself after 10 seconds, when told to, and when
//! the page closes ([`Sound::stop_mic`]).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use async_trait::async_trait;
use gio::glib;
use pikko_app_bridge::{AlertSound, SettingsEvent, SoundAppView, SoundDeviceView, SoundReply};
use pikko_shell_core::control::{WPCTL_GET_VOLUME, parse_muted, parse_volume, set_volume_args};
use pikko_syscore::text::clean_label;
use serde_json::Value;

use super::EventSink;

/// How often the level is sent while the mic test is on.
pub const MIC_TICK_MS: u64 = 100;
/// The mic test stops itself after this many ticks (10 seconds).
pub const MIC_MAX_TICKS: u32 = 100;
/// The longest device or app name shown.
const NAME_MAX: usize = 48;
/// The most devices and apps listed.
const LIST_MAX: usize = 32;

const FAILED: &str = "I couldn't change the sound. Try again.";
const NOT_LISTED: &str = "That isn't there any more. Look again.";
const NO_MIC: &str = "I couldn't find a microphone.";
const NO_PLAY: &str = "I couldn't play that sound.";

/// What the microphone test reads from: PCM that arrives while it runs.
pub trait MicStream {
    /// Takes the samples that have arrived since the last call (and forgets
    /// them).
    fn drain(&self) -> Vec<i16>;
    /// The recording has ended (the tool exited).
    fn ended(&self) -> bool;
    /// Stops the recording now.
    fn stop(&self);
}

/// The sound tools, as Settings uses them. Errors are plain words.
#[async_trait(?Send)]
pub trait SoundPort {
    /// `pw-dump`'s JSON.
    async fn pw_dump(&self) -> Result<String, String>;
    /// `wpctl <args>`: its output when it succeeds.
    async fn wpctl(&self, args: &[String]) -> Result<String, String>;
    /// `pw-play <file>`, until it has finished.
    async fn play(&self, file: &str) -> Result<(), String>;
    /// Starts `pw-record --raw --rate 8000 --channels 1 --format s16
    /// --target <node> -` and returns what it records.
    fn mic_start(&self, node: u32) -> Result<Rc<dyn MicStream>, String>;
}

/// The peak of `pcm` as a level from 0 (silence) to 100 (full scale).
pub fn peak_level(pcm: &[i16]) -> u8 {
    let peak = pcm.iter().map(|s| i64::from(*s).abs()).max().unwrap_or(0);
    ((peak * 100 + 16383) / 32767).min(100) as u8
}

/// The 16-bit little-endian samples in `bytes`; a last odd byte is left out.
pub fn pcm_of(bytes: &[u8]) -> Vec<i16> {
    bytes
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect()
}

/// The devices and apps `pw-dump` lists.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Graph {
    pub outputs: Vec<SoundDeviceView>,
    pub inputs: Vec<SoundDeviceView>,
    pub apps: Vec<SoundAppView>,
}

/// The name of the default device of `key` (`default.audio.sink`) in
/// `pw-dump`'s `default` metadata.
fn default_name(objects: &[Value], key: &str) -> Option<String> {
    objects
        .iter()
        .filter(|o| o["type"] == "PipeWire:Interface:Metadata")
        .filter(|o| o["props"]["metadata.name"] == "default")
        .filter_map(|o| o["metadata"].as_array())
        .flatten()
        .find(|m| m["key"] == key)
        .and_then(|m| match &m["value"] {
            Value::Object(v) => v.get("name").and_then(Value::as_str).map(str::to_owned),
            // Some versions print the value as JSON text.
            Value::String(s) => serde_json::from_str::<Value>(s)
                .ok()
                .and_then(|v| v["name"].as_str().map(str::to_owned)),
            _ => None,
        })
}

fn first_text(props: &Value, keys: &[&str], max: usize) -> Option<String> {
    keys.iter()
        .filter_map(|k| props[*k].as_str())
        .map(|s| clean_label(s, max).trim().to_owned())
        .find(|s| !s.is_empty())
}

/// An app's volume, 0 to 100, from its stream's `Props` (100 when unknown).
fn stream_percent(info: &Value) -> u8 {
    info["params"]["Props"]
        .as_array()
        .into_iter()
        .flatten()
        .find_map(|p| p["volume"].as_f64())
        .filter(|v| v.is_finite() && *v >= 0.0)
        .map_or(100, |v| (v * 100.0).round().min(100.0) as u8)
}

/// Reads `pw-dump`'s JSON. Anything unreadable gives nothing listed.
pub fn parse_graph(json: &str) -> Graph {
    let Ok(Value::Array(objects)) = serde_json::from_str::<Value>(json) else {
        return Graph::default();
    };
    let sink = default_name(&objects, "default.audio.sink");
    let source = default_name(&objects, "default.audio.source");
    let mut outputs: Vec<(SoundDeviceView, Option<String>)> = Vec::new();
    let mut inputs: Vec<(SoundDeviceView, Option<String>)> = Vec::new();
    let mut apps = Vec::new();
    for o in &objects {
        if o["type"] != "PipeWire:Interface:Node" {
            continue;
        }
        let Some(node) = o["id"].as_u64().and_then(|id| u32::try_from(id).ok()) else {
            continue;
        };
        let props = &o["info"]["props"];
        let node_name = props["node.name"].as_str().map(str::to_owned);
        match props["media.class"].as_str() {
            Some(c @ ("Audio/Sink" | "Audio/Source")) => {
                let list = if c == "Audio/Sink" {
                    &mut outputs
                } else {
                    &mut inputs
                };
                if list.len() < LIST_MAX {
                    let name = first_text(
                        props,
                        &["node.description", "node.nick", "node.name"],
                        NAME_MAX,
                    )
                    .unwrap_or_else(|| "Sound device".to_owned());
                    list.push((
                        SoundDeviceView {
                            node,
                            name,
                            default: false,
                        },
                        node_name,
                    ));
                }
            }
            Some("Stream/Output/Audio") if apps.len() < LIST_MAX => {
                let name = first_text(
                    props,
                    &[
                        "application.name",
                        "application.process.binary",
                        "node.name",
                    ],
                    NAME_MAX,
                )
                .unwrap_or_else(|| "An app".to_owned());
                apps.push(SoundAppView {
                    node,
                    name,
                    percent: stream_percent(&o["info"]),
                });
            }
            _ => {}
        }
    }
    let mark = |list: Vec<(SoundDeviceView, Option<String>)>,
                default: &Option<String>|
     -> Vec<SoundDeviceView> {
        let only_one = list.len() == 1;
        list.into_iter()
            .map(|(mut d, node_name)| {
                d.default = match default {
                    Some(n) => node_name.as_deref() == Some(n.as_str()),
                    None => only_one,
                };
                d
            })
            .collect()
    };
    Graph {
        outputs: mark(outputs, &sink),
        inputs: mark(inputs, &source),
        apps,
    }
}

/// What the latest list named: the only nodes a call may change.
#[derive(Default)]
struct Listed {
    outputs: Vec<u32>,
    inputs: Vec<u32>,
    apps: Vec<u32>,
    /// The input in use (or the first), for the mic test.
    mic: Option<u32>,
}

struct MicRun {
    id: u64,
    stream: Rc<dyn MicStream>,
    ticks: u32,
}

pub struct Sound {
    port: Rc<dyn SoundPort>,
    sink: RefCell<Option<Rc<dyn EventSink>>>,
    listed: RefCell<Listed>,
    mic: Rc<RefCell<Option<MicRun>>>,
    mic_id: Cell<u64>,
}

fn emit_level(sink: &Option<Rc<dyn EventSink>>, percent: u8) {
    if let (Ok(json), Some(s)) = (
        serde_json::to_string(&SettingsEvent::MicLevel { percent }),
        sink,
    ) {
        s.emit("mic_level", &json);
    }
}

impl Sound {
    pub fn new(port: Rc<dyn SoundPort>) -> Sound {
        Sound {
            port,
            sink: RefCell::new(None),
            listed: RefCell::new(Listed::default()),
            mic: Rc::new(RefCell::new(None)),
            mic_id: Cell::new(0),
        }
    }

    pub fn set_sink(&self, sink: Rc<dyn EventSink>) {
        *self.sink.borrow_mut() = Some(sink);
    }

    fn value(r: &SoundReply) -> Result<Value, String> {
        serde_json::to_value(r).map_err(|_| FAILED.to_string())
    }

    /// Looks at the sound now and remembers which nodes it named.
    async fn snapshot(&self) -> SoundReply {
        let dump = self.port.pw_dump().await.unwrap_or_default();
        let g = parse_graph(&dump);
        *self.listed.borrow_mut() = Listed {
            outputs: g.outputs.iter().map(|d| d.node).collect(),
            inputs: g.inputs.iter().map(|d| d.node).collect(),
            apps: g.apps.iter().map(|a| a.node).collect(),
            mic: g
                .inputs
                .iter()
                .find(|d| d.default)
                .or(g.inputs.first())
                .map(|d| d.node),
        };
        let (volume, muted) = if g.outputs.is_empty() {
            (None, false)
        } else {
            let args = WPCTL_GET_VOLUME.map(str::to_owned);
            match self.port.wpctl(&args).await {
                Ok(out) => (parse_volume(&out), parse_muted(&out)),
                Err(_) => (None, false),
            }
        };
        SoundReply {
            outputs: g.outputs,
            inputs: g.inputs,
            apps: g.apps,
            volume,
            muted,
        }
    }

    /// `SoundList`.
    pub async fn list(&self) -> Result<Value, String> {
        Self::value(&self.snapshot().await)
    }

    /// Runs a `wpctl` change, then answers with the sound as it is now.
    async fn changed(&self, args: Vec<String>) -> Result<Value, String> {
        self.port
            .wpctl(&args)
            .await
            .map_err(|_| FAILED.to_string())?;
        self.list().await
    }

    /// `SoundSetVolume`: the output in use, 0 to 100.
    pub async fn set_volume(&self, percent: u8) -> Result<Value, String> {
        self.changed(set_volume_args(percent).to_vec()).await
    }

    /// `SoundSetOutput`: only an output the latest list named.
    pub async fn set_output(&self, node: u32) -> Result<Value, String> {
        if !self.listed.borrow().outputs.contains(&node) {
            return Err(NOT_LISTED.into());
        }
        self.changed(vec!["set-default".into(), node.to_string()])
            .await
    }

    /// `SoundSetInput`: only an input the latest list named.
    pub async fn set_input(&self, node: u32) -> Result<Value, String> {
        if !self.listed.borrow().inputs.contains(&node) {
            return Err(NOT_LISTED.into());
        }
        self.changed(vec!["set-default".into(), node.to_string()])
            .await
    }

    /// `SoundSetAppVolume`: only an app the latest list named.
    pub async fn set_app_volume(&self, node: u32, percent: u8) -> Result<Value, String> {
        if !self.listed.borrow().apps.contains(&node) {
            return Err(NOT_LISTED.into());
        }
        self.changed(vec![
            "set-volume".into(),
            node.to_string(),
            format!("{}%", percent.min(100)),
            "-l".into(),
            "1.0".into(),
        ])
        .await
    }

    /// `SoundPlayAlert`: one of the fixed alert files, once.
    pub async fn play_alert(&self, which: AlertSound) -> Result<Value, String> {
        self.port
            .play(which.file())
            .await
            .map_err(|_| NO_PLAY.to_string())?;
        Ok(Value::Null)
    }

    /// Stops the mic test (nothing happens when it is not running).
    pub fn stop_mic(&self) {
        if let Some(run) = self.mic.borrow_mut().take() {
            run.stream.stop();
        }
    }

    /// `SoundMicTest`.
    pub async fn mic_test(&self, on: bool) -> Result<Value, String> {
        self.stop_mic();
        if !on {
            return Ok(Value::Null);
        }
        // The input in use now, not the one the page saw a while ago.
        self.snapshot().await;
        let node = self.listed.borrow().mic.ok_or_else(|| NO_MIC.to_string())?;
        let stream = self.port.mic_start(node)?;
        let id = self.mic_id.get() + 1;
        self.mic_id.set(id);
        *self.mic.borrow_mut() = Some(MicRun {
            id,
            stream,
            ticks: 0,
        });
        let mic = self.mic.clone();
        let sink = self.sink.borrow().clone();
        glib::timeout_add_local(Duration::from_millis(MIC_TICK_MS), move || {
            let (level, done) = {
                let mut g = mic.borrow_mut();
                let Some(run) = g.as_mut().filter(|r| r.id == id) else {
                    return glib::ControlFlow::Break;
                };
                run.ticks += 1;
                // What arrived becomes one number; the samples are dropped.
                let level = peak_level(&run.stream.drain());
                let done = run.ticks >= MIC_MAX_TICKS || run.stream.ended();
                if done {
                    run.stream.stop();
                    *g = None;
                }
                (level, done)
            };
            emit_level(&sink, level);
            if done {
                emit_level(&sink, 0);
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
        Ok(Value::Null)
    }
}
