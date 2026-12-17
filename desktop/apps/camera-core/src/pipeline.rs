//! Capture: a live preview in a native paintable, JPEG photos, WebM video.
//!
//! One pipeline runs while the camera is open:
//!   source ! videoconvert ! tee -> preview (gtk4paintablesink)
//!                              -> snapshot (appsink, newest frame only)
//!                              -> recording bin (added while recording)
//! The recording bin is VP8 + Opus in WebM, from gstreamer1.0-plugins-good and
//! -base only. When recording stops, or the camera is lost, the bin gets EOS so
//! the muxer finishes the file and the clip stays playable.

use std::os::fd::IntoRawFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::time::{Duration, Instant};

use gst::prelude::*;
use gstreamer as gst;
use gstreamer_app as gst_app;
use gtk4::gdk;

pub use crate::portal::CameraError;

pub enum CameraSource {
    /// The camera the portal opened: its PipeWire remote and node.
    Portal { fd: std::os::fd::OwnedFd, node: u32 },
    /// videotestsrc (and audiotestsrc for the mic). Tests only.
    Test,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CaptureEvent {
    /// Seconds recorded so far, about once a second.
    Recording(u32),
    /// The camera went away. A clip being recorded was finished first.
    Lost,
    /// Microphone loudness from 0.0 to 1.0, while recording.
    MicLevel(f32),
}

type Result<T> = std::result::Result<T, CameraError>;

fn other(e: impl std::fmt::Display) -> CameraError {
    CameraError::Other(e.to_string())
}

struct Recording {
    bin: gst::Bin,
    tee_pad: gst::Pad,
    audio_src: Option<gst::Element>,
    done: mpsc::Receiver<()>,
    path: PathBuf,
    started: Instant,
}

struct Inner {
    pipeline: gst::Pipeline,
    tee: gst::Element,
    snap: gst_app::AppSink,
    rec: Mutex<Option<Recording>>,
    tx: async_channel::Sender<CaptureEvent>,
    use_mic: bool,
    test: bool,
    stop: AtomicBool,
}

pub struct Capture {
    inner: Arc<Inner>,
    paintable: gdk::Paintable,
    rx: async_channel::Receiver<CaptureEvent>,
    mic_missing: bool,
}

fn make(factory: &str) -> Result<gst::Element> {
    gst::ElementFactory::make(factory)
        .build()
        .map_err(|_| other(format!("the media part {factory} is missing")))
}

/// A microphone source for this run, if there is one.
fn mic_source(test: bool) -> Option<gst::Element> {
    if test {
        return gst::ElementFactory::make("audiotestsrc")
            .property("is-live", true)
            .build()
            .ok();
    }
    let e = gst::ElementFactory::make("pulsesrc").build().ok()?;
    // Reaching READY opens the device, which fails when there is no microphone.
    let ok = e.set_state(gst::State::Ready).is_ok();
    let _ = e.set_state(gst::State::Null);
    ok.then_some(e)
}

impl Capture {
    pub fn open(src: CameraSource, mic: bool) -> Result<Capture> {
        gst::init().map_err(other)?;
        let pipeline = gst::Pipeline::new();
        let test = matches!(src, CameraSource::Test);

        let source = match src {
            CameraSource::Test => gst::ElementFactory::make("videotestsrc")
                .property("is-live", true)
                .name("pikko-src")
                .build()
                .map_err(|_| other("videotestsrc is missing"))?,
            CameraSource::Portal { fd, node } => {
                let e = make("pipewiresrc").map_err(|_| CameraError::NoCamera)?;
                e.set_property("fd", fd.into_raw_fd());
                if e.find_property("target-object").is_some() {
                    e.set_property_from_str("target-object", &node.to_string());
                } else {
                    e.set_property_from_str("path", &node.to_string());
                }
                e.set_property("do-timestamp", true);
                e.set_property("name", "pikko-src");
                e
            }
        };

        let convert = make("videoconvert")?;
        let tee = make("tee")?;
        tee.set_property("allow-not-linked", true);

        // Preview: native paintable, never in the web view.
        let q_prev = make("queue")?;
        q_prev.set_property_from_str("leaky", "downstream");
        q_prev.set_property("max-size-buffers", 2u32);
        let conv_prev = make("videoconvert")?;
        let sink = make("gtk4paintablesink")?;
        let paintable = sink.property::<gdk::Paintable>("paintable");

        // Snapshot: newest frame only, as RGB.
        let q_snap = make("queue")?;
        q_snap.set_property_from_str("leaky", "downstream");
        q_snap.set_property("max-size-buffers", 1u32);
        let conv_snap = make("videoconvert")?;
        let snap = gst_app::AppSink::builder()
            .caps(
                &gst::Caps::builder("video/x-raw")
                    .field("format", "RGB")
                    .build(),
            )
            .max_buffers(1)
            .drop(true)
            .sync(false)
            .build();

        pipeline
            .add_many([
                &source,
                &convert,
                &tee,
                &q_prev,
                &conv_prev,
                &sink,
                &q_snap,
                &conv_snap,
                snap.upcast_ref(),
            ])
            .map_err(other)?;
        gst::Element::link_many([&source, &convert, &tee]).map_err(other)?;
        gst::Element::link_many([&tee, &q_prev, &conv_prev, &sink]).map_err(other)?;
        gst::Element::link_many([&tee, &q_snap, &conv_snap, snap.upcast_ref()]).map_err(other)?;

        let use_mic = mic && mic_source(test).is_some();
        let (tx, rx) = async_channel::unbounded();
        let inner = Arc::new(Inner {
            pipeline: pipeline.clone(),
            tee,
            snap,
            rec: Mutex::new(None),
            tx,
            use_mic,
            test,
            stop: AtomicBool::new(false),
        });

        // A busy camera fails here, not at build time.
        if pipeline.set_state(gst::State::Playing).is_err() {
            let _ = pipeline.set_state(gst::State::Null);
            return Err(CameraError::Busy);
        }
        let bus = pipeline.bus().ok_or_else(|| other("no message bus"))?;
        spawn_bus_thread(Arc::downgrade(&inner), bus);
        Ok(Capture {
            inner,
            paintable,
            rx,
            mic_missing: mic && !use_mic,
        })
    }

    /// Some(NoMic) when a microphone was asked for and none was found: the
    /// video still records, silent, and the app should say so.
    pub fn mic_problem(&self) -> Option<CameraError> {
        self.mic_missing.then_some(CameraError::NoMic)
    }

    /// The live preview. Show it in a `gtk::Picture`; call this on the main thread.
    pub fn preview_paintable(&self) -> gdk::Paintable {
        self.paintable.clone()
    }

    pub fn events(&self) -> async_channel::Receiver<CaptureEvent> {
        self.rx.clone()
    }

    /// The newest frame as RGB, kept in memory only (a scan page, or a
    /// brightness check). Nothing is written.
    pub fn snapshot(&self) -> Result<image::RgbImage> {
        let sample = self
            .inner
            .snap
            .try_pull_sample(gst::ClockTime::from_seconds(2))
            .ok_or_else(|| other("the camera gave no picture"))?;
        let caps = sample
            .caps()
            .ok_or_else(|| other("the picture has no size"))?;
        let s = caps
            .structure(0)
            .ok_or_else(|| other("the picture has no size"))?;
        let w = s.get::<i32>("width").map_err(other)? as usize;
        let h = s.get::<i32>("height").map_err(other)? as usize;
        let buf = sample
            .buffer()
            .ok_or_else(|| other("the picture is empty"))?;
        let map = buf.map_readable().map_err(other)?;
        // Rows of RGB are padded to a multiple of 4 bytes.
        let stride = (w * 3 + 3) & !3;
        if map.len() < stride * h {
            return Err(other("the picture is cut short"));
        }
        let mut rgb = Vec::with_capacity(w * h * 3);
        for row in 0..h {
            rgb.extend_from_slice(&map[row * stride..row * stride + w * 3]);
        }
        image::RgbImage::from_raw(w as u32, h as u32, rgb)
            .ok_or_else(|| other("the picture is the wrong size"))
    }

    /// Save the current frame as `Photo YYYY-MM-DD HH.MM.SS.jpg` in `dir`.
    pub fn photo(&self, dir: &Path) -> Result<PathBuf> {
        let img = self.snapshot()?;

        let path = unique_path(dir, "Photo", "jpg");
        let part = path.with_extension("jpg.part");
        let saved = (|| -> std::result::Result<(), Box<dyn std::error::Error>> {
            let file = std::fs::File::create(&part)?;
            let mut out = std::io::BufWriter::new(file);
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92).encode_image(&img)?;
            std::io::Write::flush(&mut out)?;
            std::fs::rename(&part, &path)?;
            Ok(())
        })();
        if let Err(e) = saved {
            let _ = std::fs::remove_file(&part);
            return Err(other(e));
        }
        Ok(path)
    }

    /// Start recording WebM (VP8, plus Opus when a microphone is in use).
    /// Returns the clip's path, so the app can name it if the camera is lost.
    pub fn start_video(&self, dir: &Path) -> Result<PathBuf> {
        let mut slot = self.inner.rec.lock().unwrap();
        if slot.is_some() {
            return Err(other("already recording"));
        }
        let path = unique_path(dir, "Video", "webm");
        let rec = build_recording(&self.inner, path.clone())?;
        *slot = Some(rec);
        Ok(path)
    }

    /// Finish the clip and return its path.
    pub fn stop_video(&self) -> Result<PathBuf> {
        let rec = self
            .inner
            .rec
            .lock()
            .unwrap()
            .take()
            .ok_or_else(|| other("not recording"))?;
        finish_recording(&self.inner, rec)
    }

    /// Cut the source off without warning, as unplugging would. For tests.
    #[doc(hidden)]
    pub fn simulate_unplug(&self) {
        if let Some(src) = self.inner.pipeline.by_name("pikko-src") {
            let _ = src.set_state(gst::State::Null);
        }
        handle_lost(&self.inner);
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.inner.stop.store(true, Ordering::SeqCst);
        // Keep a clip that is still being recorded.
        if let Some(rec) = self.inner.rec.lock().unwrap().take() {
            let _ = finish_recording(&self.inner, rec);
        }
        let _ = self.inner.pipeline.set_state(gst::State::Null);
    }
}

fn unique_path(dir: &Path, kind: &str, ext: &str) -> PathBuf {
    let stamp = chrono::Local::now().format("%Y-%m-%d %H.%M.%S");
    let mut path = dir.join(format!("{kind} {stamp}.{ext}"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{kind} {stamp} ({n}).{ext}"));
        n += 1;
    }
    path
}

fn build_recording(inner: &Arc<Inner>, path: PathBuf) -> Result<Recording> {
    let bin = gst::Bin::new();
    let q_in = make("queue")?;
    let convert = make("videoconvert")?;
    let enc = make("vp8enc")?;
    enc.set_property("deadline", 1i64);
    enc.set_property("cpu-used", 4i32);
    enc.set_property("keyframe-max-dist", 60i32);
    let q_out = make("queue")?;
    let mux = make("webmmux")?;
    let file = gst::ElementFactory::make("filesink")
        .property("location", path.to_string_lossy().to_string())
        .build()
        .map_err(other)?;
    bin.add_many([&q_in, &convert, &enc, &q_out, &mux, &file])
        .map_err(other)?;
    gst::Element::link_many([&q_in, &convert, &enc, &q_out, &mux, &file]).map_err(other)?;

    let mut audio_src = None;
    if inner.use_mic {
        if let Some(src) = mic_source(inner.test) {
            let level = gst::ElementFactory::make("level")
                .property("post-messages", true)
                .property("interval", 100_000_000u64)
                .build()
                .map_err(other)?;
            let aconv = make("audioconvert")?;
            let ares = make("audioresample")?;
            let aenc = make("opusenc")?;
            let aq = make("queue")?;
            bin.add_many([&src, &level, &aconv, &ares, &aenc, &aq])
                .map_err(other)?;
            gst::Element::link_many([&src, &level, &aconv, &ares, &aenc, &aq, &mux])
                .map_err(other)?;
            audio_src = Some(src);
        }
    }

    let sink_pad = q_in.static_pad("sink").ok_or_else(|| other("no pad"))?;
    let ghost = gst::GhostPad::builder_with_target(&sink_pad)
        .map_err(other)?
        .name("sink")
        .build();
    bin.add_pad(&ghost).map_err(other)?;

    // Tell me when the file has seen the end of the stream.
    let (done_tx, done) = mpsc::channel();
    let file_pad = file.static_pad("sink").ok_or_else(|| other("no pad"))?;
    file_pad.add_probe(gst::PadProbeType::EVENT_DOWNSTREAM, move |_, info| {
        if let Some(gst::PadProbeData::Event(ev)) = &info.data {
            if ev.type_() == gst::EventType::Eos {
                let _ = done_tx.send(());
            }
        }
        gst::PadProbeReturn::Ok
    });

    inner.pipeline.add(&bin).map_err(other)?;
    let tee_pad = inner
        .tee
        .request_pad_simple("src_%u")
        .ok_or_else(|| other("no feed"))?;
    let undo = |inner: &Inner, bin: &gst::Bin, pad: &gst::Pad| {
        let _ = bin.set_state(gst::State::Null);
        let _ = inner.pipeline.remove(bin);
        inner.tee.release_request_pad(pad);
    };
    if bin.sync_state_with_parent().is_err() {
        undo(inner, &bin, &tee_pad);
        return Err(other("could not start recording"));
    }
    if tee_pad.link(&ghost).is_err() {
        undo(inner, &bin, &tee_pad);
        return Err(other("could not start recording"));
    }
    Ok(Recording {
        bin,
        tee_pad,
        audio_src,
        done,
        path,
        started: Instant::now(),
    })
}

/// Send EOS through the clip's bin, wait for the file to see it, then tidy up.
fn finish_recording(inner: &Inner, rec: Recording) -> Result<PathBuf> {
    if let Some(sink) = rec.tee_pad.peer().or_else(|| rec.bin.static_pad("sink")) {
        let _ = rec.tee_pad.unlink(&sink);
        sink.send_event(gst::event::Eos::new());
    }
    if let Some(a) = &rec.audio_src {
        a.send_event(gst::event::Eos::new());
    }
    let ended = rec.done.recv_timeout(Duration::from_secs(5)).is_ok();
    let _ = rec.bin.set_state(gst::State::Null);
    let _ = inner.pipeline.remove(&rec.bin);
    inner.tee.release_request_pad(&rec.tee_pad);
    if ended {
        Ok(rec.path)
    } else if rec.path.exists() {
        // The muxer did not finish in time, but what was written is kept.
        Ok(rec.path)
    } else {
        Err(other("the clip could not be saved"))
    }
}

fn handle_lost(inner: &Inner) {
    if let Some(rec) = inner.rec.lock().unwrap().take() {
        let _ = finish_recording(inner, rec);
    }
    let _ = inner.tx.try_send(CaptureEvent::Lost);
}

fn spawn_bus_thread(inner: Weak<Inner>, bus: gst::Bus) {
    std::thread::spawn(move || {
        let mut last_secs = 0u32;
        loop {
            let Some(me) = inner.upgrade() else { return };
            if me.stop.load(Ordering::SeqCst) {
                return;
            }
            let msg = bus.timed_pop_filtered(
                gst::ClockTime::from_mseconds(250),
                &[gst::MessageType::Error, gst::MessageType::Element],
            );
            if let Some(msg) = msg {
                match msg.view() {
                    gst::MessageView::Error(_) => {
                        // Only the source going away counts as the camera being lost.
                        let from_source = msg
                            .src()
                            .and_then(|s| s.downcast_ref::<gst::Element>())
                            .map(|e| {
                                e.factory().is_some_and(|f| {
                                    matches!(f.name().as_str(), "pipewiresrc" | "videotestsrc")
                                })
                            })
                            .unwrap_or(false);
                        if from_source {
                            handle_lost(&me);
                        }
                    }
                    gst::MessageView::Element(el) => {
                        if let Some(s) = el.structure() {
                            if s.name() == "level" {
                                if let Some(l) = mic_level(s) {
                                    let _ = me.tx.try_send(CaptureEvent::MicLevel(l));
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            let secs = me
                .rec
                .lock()
                .unwrap()
                .as_ref()
                .map(|r| r.started.elapsed().as_secs() as u32);
            match secs {
                Some(s) if s != last_secs => {
                    last_secs = s;
                    let _ = me.tx.try_send(CaptureEvent::Recording(s));
                }
                None => last_secs = 0,
                _ => {}
            }
        }
    });
}

/// `level` reports decibels per channel; turn the loudest into 0.0 to 1.0.
fn mic_level(s: &gst::StructureRef) -> Option<f32> {
    let rms = s.get::<gst::glib::ValueArray>("rms").ok()?;
    let db = rms
        .iter()
        .filter_map(|v| v.get::<f64>().ok())
        .fold(f64::NEG_INFINITY, f64::max);
    if !db.is_finite() {
        return Some(0.0);
    }
    Some((10f64.powf(db / 20.0)).clamp(0.0, 1.0) as f32)
}
