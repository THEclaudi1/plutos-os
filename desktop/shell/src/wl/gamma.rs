//! Night light through `zwlr_gamma_control_manager_v1` (a privileged
//! protocol labwc offers on its real socket): while it is on, every output
//! gets a gamma control and a ramp from the blackbody approximation at the
//! chosen temperature (`pikko_shell_core::control::gamma_ramp`); outputs
//! plugged in meanwhile get one too. Off destroys the controls, and the
//! compositor puts each output's own gamma back.
//!
//! Each change is reported to the main loop as [`WlEvent::Gamma`] (the
//! test hooks show it as `State().gamma`).

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Seek, SeekFrom, Write};
use std::os::fd::AsFd;

use pikko_shell_core::control::gamma_ramp;
use pikko_shell_core::test_state::GammaInfo;
use rustix::fs::{MemfdFlags, memfd_create};
use wayland_client::backend::ObjectId;
use wayland_client::globals::GlobalList;
use wayland_client::protocol::wl_output;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols_wlr::gamma_control::v1::client::{
    zwlr_gamma_control_manager_v1::{self, ZwlrGammaControlManagerV1},
    zwlr_gamma_control_v1::{self, ZwlrGammaControlV1},
};

use super::{State, WlEvent};

/// The largest gamma table accepted from a compositor (per channel).
const MAX_SIZE: u32 = 65_536;

/// One output's control and what the compositor said about it.
struct Control {
    control: Option<ZwlrGammaControlV1>,
    size: u32,
    applied: bool,
    failed: bool,
}

/// Night light's side of the worker.
#[derive(Default)]
pub struct Gamma {
    manager: Option<ZwlrGammaControlManagerV1>,
    qh: Option<QueueHandle<State>>,
    /// `Some(kelvin)` while Night light is on.
    temperature: Option<u32>,
    /// By the output's object id.
    controls: HashMap<ObjectId, Control>,
}

/// Binds the manager, when the compositor offers it.
pub fn bind(state: &mut State, globals: &GlobalList, qh: &QueueHandle<State>) {
    match globals.bind::<ZwlrGammaControlManagerV1, _, _>(qh, 1..=1, ()) {
        Ok(m) => state.gamma.manager = Some(m),
        Err(e) => eprintln!(
            "pikko-shell: no gamma control here ({e}); Night light can't change the screen"
        ),
    }
    state.gamma.qh = Some(qh.clone());
}

/// Night light on at `Some(kelvin)`, or off.
pub fn set(state: &mut State, temperature: Option<u32>) {
    state.gamma.temperature = temperature;
    match temperature {
        Some(k) => {
            let outputs: Vec<wl_output::WlOutput> = state.outputs.values().cloned().collect();
            for output in &outputs {
                bind_output(state, output);
            }
            for c in state.gamma.controls.values_mut() {
                if c.size > 0 {
                    apply(c, k);
                }
            }
        }
        None => {
            for (_, c) in state.gamma.controls.drain() {
                if let Some(control) = c.control {
                    control.destroy();
                }
            }
        }
    }
    report(state);
}

/// A new output while Night light is on gets its control.
pub fn output_added(state: &mut State, output: &wl_output::WlOutput) {
    if state.gamma.temperature.is_some() {
        bind_output(state, output);
        report(state);
    }
}

/// An output went: its control goes with it.
pub fn output_gone(state: &mut State, output: &ObjectId) {
    if let Some(c) = state.gamma.controls.remove(output) {
        if let Some(control) = c.control {
            control.destroy();
        }
        report(state);
    }
}

fn bind_output(state: &mut State, output: &wl_output::WlOutput) {
    let (Some(manager), Some(qh)) = (&state.gamma.manager, &state.gamma.qh) else {
        return;
    };
    if state.gamma.controls.contains_key(&output.id()) {
        return;
    }
    let control = manager.get_gamma_control(output, qh, output.id());
    state.gamma.controls.insert(
        output.id(),
        Control {
            control: Some(control),
            size: 0,
            applied: false,
            failed: false,
        },
    );
}

/// Hands `c`'s compositor a ramp for `kelvin`.
fn apply(c: &mut Control, kelvin: u32) {
    let Some(control) = &c.control else { return };
    match ramp_file(c.size, kelvin) {
        Ok(file) => {
            control.set_gamma(file.as_fd());
            c.applied = true;
        }
        Err(e) => eprintln!("pikko-shell: Night light's gamma table not written: {e}"),
    }
}

/// The ramp in an anonymous file, at offset 0 (the compositor reads it from
/// there).
fn ramp_file(size: u32, kelvin: u32) -> io::Result<File> {
    let ramp = gamma_ramp(size as usize, kelvin);
    let bytes: Vec<u8> = ramp.iter().flat_map(|v| v.to_ne_bytes()).collect();
    let fd = memfd_create("pikko-gamma", MemfdFlags::CLOEXEC)?;
    let mut file = File::from(fd);
    file.write_all(&bytes)?;
    file.seek(SeekFrom::Start(0))?;
    Ok(file)
}

/// Every output's state, by name, to the main loop.
fn report(state: &mut State) {
    let mut infos: Vec<GammaInfo> = state
        .gamma
        .controls
        .iter()
        .map(|(id, c)| GammaInfo {
            output: state.output_names.get(id).cloned().unwrap_or_default(),
            bound: c.control.is_some() || c.failed,
            size: c.size,
            applied: c.applied,
            failed: c.failed,
        })
        .collect();
    infos.sort_by(|a, b| a.output.cmp(&b.output));
    state.emit(WlEvent::Gamma(infos));
}

impl Dispatch<ZwlrGammaControlManagerV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ZwlrGammaControlManagerV1,
        _: zwlr_gamma_control_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrGammaControlV1, ObjectId> for State {
    fn event(
        state: &mut Self,
        control: &ZwlrGammaControlV1,
        event: zwlr_gamma_control_v1::Event,
        output: &ObjectId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let temperature = state.gamma.temperature;
        let Some(c) = state.gamma.controls.get_mut(output) else {
            return;
        };
        if c.control.as_ref() != Some(control) {
            return;
        }
        match event {
            zwlr_gamma_control_v1::Event::GammaSize { size } => {
                c.size = size.min(MAX_SIZE);
                if let Some(k) = temperature
                    && c.size > 0
                {
                    apply(c, k);
                }
            }
            // Another client holds this output's gamma, or the output
            // can't take a table: no Night light there.
            zwlr_gamma_control_v1::Event::Failed => {
                c.failed = true;
                c.applied = false;
                if let Some(control) = c.control.take() {
                    control.destroy();
                }
            }
            _ => {}
        }
        report(state);
    }
}
