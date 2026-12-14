//! The screens through `zwlr_output_manager_v1` (versions 1–4), a
//! privileged protocol labwc offers only on its real socket: every head
//! (connected monitor, on or off) with its make, model, serial, physical
//! size and modes, reported as [`WlEvent::Heads`] after each change the
//! compositor makes; and a [`Layout`] applied when the host asks
//! ([`WlCommand::ApplyLayout`]): tested first, then applied.
//!
//! A layout the screens already have is not applied again. One that the
//! compositor cancels (the screens changed meanwhile) is tried again after
//! its next report; one it refuses is dropped (and logged). Make, model and
//! serial are passed on as the monitor gives them; the host makes them
//! plain.

use std::collections::HashMap;

use pikko_shell_core::outputs::{Head, Layout, Mode, connector_order, is_internal};
use wayland_client::backend::ObjectId;
use wayland_client::globals::GlobalList;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, event_created_child};
use wayland_protocols_wlr::output_management::v1::client::{
    zwlr_output_configuration_head_v1::{self, ZwlrOutputConfigurationHeadV1},
    zwlr_output_configuration_v1::{self, ZwlrOutputConfigurationV1},
    zwlr_output_head_v1::{self, ZwlrOutputHeadV1},
    zwlr_output_manager_v1::{self, ZwlrOutputManagerV1},
    zwlr_output_mode_v1::{self, ZwlrOutputModeV1},
};

use super::{State, WlEvent};

/// How close two scales must be to count as the same.
const SCALE_EPSILON: f64 = 0.001;

/// One head as the compositor last described it.
struct HeadState {
    proxy: ZwlrOutputHeadV1,
    name: String,
    make: String,
    model: String,
    serial: String,
    phys_mm: (u32, u32),
    enabled: bool,
    position: (i32, i32),
    scale: f64,
    current_mode: Option<ObjectId>,
    modes: Vec<ObjectId>,
}

#[derive(Clone, Copy, Default)]
struct ModeState {
    width: u32,
    height: u32,
    refresh_mhz: u32,
    preferred: bool,
}

/// A configuration the compositor is answering: tested (then applied with
/// a new one) or applied.
struct InFlight {
    config: ZwlrOutputConfigurationV1,
    layout: Layout,
    applying: bool,
}

/// The screens' side of the worker.
#[derive(Default)]
pub struct Outputs {
    manager: Option<ZwlrOutputManagerV1>,
    qh: Option<QueueHandle<State>>,
    /// The serial of the compositor's last complete report.
    serial: Option<u32>,
    heads: HashMap<ObjectId, HeadState>,
    modes: HashMap<ObjectId, (ZwlrOutputModeV1, ModeState)>,
    /// The layout asked for and not yet applied.
    wanted: Option<Layout>,
    in_flight: Option<InFlight>,
}

/// Binds the manager, or logs why the screens can't be arranged.
pub fn bind(state: &mut State, globals: &GlobalList, qh: &QueueHandle<State>) {
    match globals.bind::<ZwlrOutputManagerV1, _, _>(qh, 1..=4, ()) {
        Ok(m) => state.screens.manager = Some(m),
        Err(e) => eprintln!(
            "pikko-shell: no zwlr_output_manager_v1 ({e}); screen layouts are not remembered"
        ),
    }
    state.screens.qh = Some(qh.clone());
}

/// Sets the screens up as `layout` says (when they aren't already).
pub fn apply(state: &mut State, layout: Layout) {
    state.screens.wanted = Some(layout);
    try_apply(state);
}

/// The heads as the host sees them, by connector name.
fn heads(state: &State) -> Vec<Head> {
    let o = &state.screens;
    let mut out: Vec<Head> = o
        .heads
        .values()
        .filter(|h| !h.name.is_empty())
        .map(|h| {
            let mut modes: Vec<Mode> = h
                .modes
                .iter()
                .filter_map(|id| {
                    let (_, m) = o.modes.get(id)?;
                    Some(Mode {
                        width: m.width,
                        height: m.height,
                        refresh_mhz: m.refresh_mhz,
                        preferred: m.preferred,
                        current: h.enabled && h.current_mode.as_ref() == Some(id),
                    })
                })
                .collect();
            // A custom mode isn't listed: the size wl_output reports.
            if h.enabled
                && !modes.iter().any(|m| m.current)
                && let Some((width, height, refresh_mhz)) = state.output_size(&h.name)
            {
                modes.push(Mode {
                    width,
                    height,
                    refresh_mhz,
                    preferred: false,
                    current: true,
                });
            }
            Head {
                name: h.name.clone(),
                make: h.make.clone(),
                model: h.model.clone(),
                serial: h.serial.clone(),
                phys_mm: h.phys_mm,
                modes,
                internal: is_internal(&h.name),
            }
        })
        .collect();
    out.sort_by(|a, b| connector_order(&a.name, &b.name));
    out
}

/// Whether the screens already are as `layout` says.
fn matches(o: &Outputs, layout: &Layout) -> bool {
    o.heads.values().all(|h| {
        let Some(p) = layout.get(&h.name) else {
            return true;
        };
        if p.config.enabled != h.enabled {
            return false;
        }
        if !h.enabled {
            return true;
        }
        let mode_ok = match p.config.mode {
            None => true,
            Some(want) => h
                .current_mode
                .as_ref()
                .and_then(|id| o.modes.get(id))
                .is_some_and(|(_, m)| {
                    (m.width, m.height, m.refresh_mhz)
                        == (want.width, want.height, want.refresh_mhz)
                }),
        };
        mode_ok
            && h.position == (p.config.x, p.config.y)
            && (h.scale - p.config.scale).abs() < SCALE_EPSILON
    })
}

/// Starts testing the wanted layout, when the compositor has reported and
/// nothing else is in flight.
fn try_apply(state: &mut State) {
    let o = &mut state.screens;
    if o.in_flight.is_some() || o.serial.is_none() {
        return;
    }
    let Some(layout) = o.wanted.take() else {
        return;
    };
    if matches(o, &layout) {
        return;
    }
    if !layout
        .heads
        .iter()
        .any(|p| p.config.enabled && o.heads.values().any(|h| h.name == p.name))
    {
        eprintln!("pikko-shell: a screen layout with no screen on was not applied");
        return;
    }
    if let Some(config) = configure(o, &layout) {
        config.test();
        o.in_flight = Some(InFlight {
            config,
            layout,
            applying: false,
        });
    }
}

/// A configuration of every head for `layout` (heads it doesn't name stay
/// as they are).
fn configure(o: &Outputs, layout: &Layout) -> Option<ZwlrOutputConfigurationV1> {
    let manager = o.manager.as_ref()?;
    let qh = o.qh.as_ref()?;
    let config = manager.create_configuration(o.serial?, qh, ());
    for h in o.heads.values() {
        let (enabled, position, scale, mode) = match layout.get(&h.name) {
            Some(p) => (
                p.config.enabled,
                (p.config.x, p.config.y),
                p.config.scale,
                p.config.mode,
            ),
            None => (h.enabled, h.position, h.scale, None),
        };
        if !enabled {
            config.disable_head(&h.proxy);
            continue;
        }
        let head = config.enable_head(&h.proxy, qh, ());
        head.set_position(position.0, position.1);
        head.set_scale(scale);
        let listed = |want: Mode| {
            h.modes.iter().find(|id| {
                o.modes.get(*id).is_some_and(|(_, m)| {
                    (m.width, m.height, m.refresh_mhz)
                        == (want.width, want.height, want.refresh_mhz)
                })
            })
        };
        match mode {
            Some(want) => match listed(want).and_then(|id| o.modes.get(id)) {
                Some((m, _)) => head.set_mode(m),
                None => head.set_custom_mode(
                    i32::try_from(want.width).unwrap_or(i32::MAX),
                    i32::try_from(want.height).unwrap_or(i32::MAX),
                    i32::try_from(want.refresh_mhz).unwrap_or(0),
                ),
            },
            // Turned on with no mode chosen: its preferred one (a head
            // that was on keeps the mode it has).
            None if !h.enabled => {
                let preferred = h
                    .modes
                    .iter()
                    .filter_map(|id| o.modes.get(id))
                    .find(|(_, m)| m.preferred)
                    .or_else(|| h.modes.first().and_then(|id| o.modes.get(id)));
                if let Some((m, _)) = preferred {
                    head.set_mode(m);
                }
            }
            None => {}
        }
    }
    Some(config)
}

impl Dispatch<ZwlrOutputManagerV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ZwlrOutputManagerV1,
        event: zwlr_output_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_output_manager_v1::Event::Head { head } => {
                state.screens.heads.insert(
                    head.id(),
                    HeadState {
                        proxy: head,
                        name: String::new(),
                        make: String::new(),
                        model: String::new(),
                        serial: String::new(),
                        phys_mm: (0, 0),
                        enabled: false,
                        position: (0, 0),
                        scale: 1.0,
                        current_mode: None,
                        modes: Vec::new(),
                    },
                );
            }
            zwlr_output_manager_v1::Event::Done { serial } => {
                state.screens.serial = Some(serial);
                let heads = heads(state);
                state.emit(WlEvent::Heads(heads));
                try_apply(state);
            }
            zwlr_output_manager_v1::Event::Finished => {
                eprintln!("pikko-shell: the compositor stopped reporting screens");
                let o = &mut state.screens;
                o.manager = None;
                o.serial = None;
                o.heads.clear();
                o.modes.clear();
                o.wanted = None;
                o.in_flight = None;
            }
            _ => {}
        }
    }

    event_created_child!(State, ZwlrOutputManagerV1, [
        zwlr_output_manager_v1::EVT_HEAD_OPCODE => (ZwlrOutputHeadV1, ()),
    ]);
}

impl Dispatch<ZwlrOutputHeadV1, ()> for State {
    fn event(
        state: &mut Self,
        head: &ZwlrOutputHeadV1,
        event: zwlr_output_head_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwlr_output_head_v1::Event;
        let o = &mut state.screens;
        if let Event::Finished = event {
            if let Some(h) = o.heads.remove(&head.id()) {
                for id in h.modes {
                    o.modes.remove(&id);
                }
            }
            if head.version() >= 3 {
                head.release();
            }
            return;
        }
        let Some(h) = o.heads.get_mut(&head.id()) else {
            return;
        };
        let size = |v: i32| u32::try_from(v).unwrap_or(0);
        match event {
            Event::Name { name } => h.name = name,
            Event::Make { make } => h.make = make,
            Event::Model { model } => h.model = model,
            Event::SerialNumber { serial_number } => h.serial = serial_number,
            Event::PhysicalSize { width, height } => h.phys_mm = (size(width), size(height)),
            Event::Mode { mode } => {
                h.modes.push(mode.id());
                o.modes.insert(mode.id(), (mode, ModeState::default()));
            }
            Event::Enabled { enabled } => {
                h.enabled = enabled != 0;
                if !h.enabled {
                    h.current_mode = None;
                }
            }
            Event::CurrentMode { mode } => h.current_mode = Some(mode.id()),
            Event::Position { x, y } => h.position = (x, y),
            Event::Scale { scale } => h.scale = scale,
            _ => {}
        }
    }

    event_created_child!(State, ZwlrOutputHeadV1, [
        zwlr_output_head_v1::EVT_MODE_OPCODE => (ZwlrOutputModeV1, ()),
    ]);
}

impl Dispatch<ZwlrOutputModeV1, ()> for State {
    fn event(
        state: &mut Self,
        mode: &ZwlrOutputModeV1,
        event: zwlr_output_mode_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwlr_output_mode_v1::Event;
        let o = &mut state.screens;
        if let Event::Finished = event {
            o.modes.remove(&mode.id());
            for h in o.heads.values_mut() {
                h.modes.retain(|id| *id != mode.id());
                if h.current_mode.as_ref() == Some(&mode.id()) {
                    h.current_mode = None;
                }
            }
            if mode.version() >= 3 {
                mode.release();
            }
            return;
        }
        let Some((_, m)) = o.modes.get_mut(&mode.id()) else {
            return;
        };
        let size = |v: i32| u32::try_from(v).unwrap_or(0);
        match event {
            Event::Size { width, height } => {
                m.width = size(width);
                m.height = size(height);
            }
            Event::Refresh { refresh } => m.refresh_mhz = size(refresh),
            Event::Preferred => m.preferred = true,
            _ => {}
        }
    }
}

impl Dispatch<ZwlrOutputConfigurationV1, ()> for State {
    fn event(
        state: &mut Self,
        config: &ZwlrOutputConfigurationV1,
        event: zwlr_output_configuration_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwlr_output_configuration_v1::Event;
        let o = &mut state.screens;
        let Some(flight) = o.in_flight.take_if(|f| &f.config == config) else {
            config.destroy();
            return;
        };
        config.destroy();
        match event {
            // Tested: now applied, with a configuration of its own.
            Event::Succeeded if !flight.applying => {
                if let Some(config) = configure(o, &flight.layout) {
                    config.apply();
                    o.in_flight = Some(InFlight {
                        config,
                        applying: true,
                        layout: flight.layout,
                    });
                }
            }
            Event::Succeeded => {}
            Event::Failed => {
                eprintln!(
                    "pikko-shell: the compositor refused a screen layout{}",
                    if flight.applying { "" } else { " (test)" }
                );
            }
            // The screens changed meanwhile: tried again after the next
            // report, unless something newer is wanted by then.
            Event::Cancelled => {
                if o.wanted.is_none() {
                    o.wanted = Some(flight.layout);
                }
            }
            _ => {}
        }
        try_apply(state);
    }
}

impl Dispatch<ZwlrOutputConfigurationHeadV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ZwlrOutputConfigurationHeadV1,
        _: zwlr_output_configuration_head_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
