//! The microphone level meter of the call check: a small pipeline that listens
//! and reports loudness. Nothing is recorded or kept; the level goes only to
//! the Camera's own page.

use gst::prelude::*;
use gstreamer as gst;

/// Listening while this is alive; dropping it lets the microphone go.
pub struct Meter {
    pipeline: gst::Pipeline,
    _watch: gst::bus::BusWatchGuard,
}

impl Meter {
    /// `on_level` gets 0.0 to 1.0 about ten times a second; `on_missing` is
    /// called (once) when there is no microphone to listen to. Both run on the
    /// main thread.
    pub fn start(
        test: bool,
        on_level: impl Fn(f32) + 'static,
        on_missing: impl Fn() + 'static,
    ) -> Option<Meter> {
        gst::init().ok()?;
        let source = if test {
            "audiotestsrc is-live=true"
        } else {
            "pulsesrc"
        };
        let desc =
            format!("{source} ! level post-messages=true interval=100000000 ! fakesink sync=false");
        let pipeline = gst::parse::launch(&desc)
            .ok()?
            .downcast::<gst::Pipeline>()
            .ok()?;
        let bus = pipeline.bus()?;
        let missing = std::cell::Cell::new(false);
        let watch = bus
            .add_watch_local(move |_, msg| {
                match msg.view() {
                    gst::MessageView::Element(el) => {
                        if let Some(s) = el.structure()
                            && s.name() == "level"
                            && let Some(l) = level_of(s)
                        {
                            on_level(l);
                        }
                    }
                    gst::MessageView::Error(_) => {
                        if !missing.replace(true) {
                            on_missing();
                        }
                    }
                    _ => {}
                }
                gst::glib::ControlFlow::Continue
            })
            .ok()?;
        if pipeline.set_state(gst::State::Playing).is_err() {
            let _ = pipeline.set_state(gst::State::Null);
            return None;
        }
        Some(Meter {
            pipeline,
            _watch: watch,
        })
    }
}

impl Drop for Meter {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

/// `level` reports decibels per channel; the loudest becomes 0.0 to 1.0.
fn level_of(s: &gst::StructureRef) -> Option<f32> {
    let rms = s.get::<gst::glib::ValueArray>("rms").ok()?;
    let db = rms
        .iter()
        .filter_map(|v| v.get::<f64>().ok())
        .fold(f64::NEG_INFINITY, f64::max);
    if !db.is_finite() {
        return Some(0.0);
    }
    Some(10f64.powf(db / 20.0).clamp(0.0, 1.0) as f32)
}
