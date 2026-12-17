//! Idle and screen power on the worker's connection:
//! `ext_idle_notifier_v1` (a notification that fires after the given time
//! without input, and says when input comes back; labwc honours Wayland
//! idle inhibitors, so the notification never fires while one is held) and
//! `zwlr_output_power_manager_v1` (every output's power mode).
//!
//! The main loop owns the policy (`services::idle`): it asks for one
//! timeout at a time ([`set_timeout`], re-registered when the power source
//! changes) and for the screens off or on ([`screen_power`]). What happens
//! here is only the protocol. Events go back as [`WlEvent::Idle`].
//! Beside that single timeout, [`watch`] keeps any number of generic watches
//! by id (`Idled`/`Resumed` carry the id), for the sleep timer.
//!
//! Without the idle notifier, nothing ever fires (logged once); without the
//! power manager the screens just stay on (logged once), and the lock still
//! follows the policy.

use std::collections::HashMap;
use std::time::Duration;

use wayland_client::backend::ObjectId;
use wayland_client::globals::GlobalList;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1::{self, ExtIdleNotificationV1},
    ext_idle_notifier_v1::{self, ExtIdleNotifierV1},
};
use wayland_protocols_wlr::output_power_management::v1::client::{
    zwlr_output_power_manager_v1::{self, ZwlrOutputPowerManagerV1},
    zwlr_output_power_v1::{self, ZwlrOutputPowerV1},
};

use super::{State, WlEvent};

/// The idle side of the worker.
#[derive(Default)]
pub struct Idle {
    notifier: Option<ExtIdleNotifierV1>,
    manager: Option<ZwlrOutputPowerManagerV1>,
    qh: Option<QueueHandle<State>>,
    /// The notification registered now, and which registration it is (a
    /// destroyed notification's late events are ignored).
    notification: Option<ExtIdleNotificationV1>,
    generation: u64,
    /// The generic watches by id (a registration counter tells a
    /// destroyed one's late events apart).
    watches: HashMap<u32, ExtIdleNotificationV1>,
    watch_generation: u64,
    /// One power control per output while the screens are off.
    controls: HashMap<ObjectId, ZwlrOutputPowerV1>,
    /// The screens are meant to be off now (outputs plugged in meanwhile
    /// are switched off too).
    off: bool,
}

/// Binds what the compositor offers.
pub fn bind(state: &mut State, globals: &GlobalList, qh: &QueueHandle<State>) {
    state.idle.qh = Some(qh.clone());
    match globals.bind::<ExtIdleNotifierV1, _, _>(qh, 1..=1, ()) {
        Ok(n) => state.idle.notifier = Some(n),
        Err(e) => eprintln!(
            "pikko-shell: no idle notification here ({e}); the screens won't turn off by themselves"
        ),
    }
    match globals.bind::<ZwlrOutputPowerManagerV1, _, _>(qh, 1..=1, ()) {
        Ok(m) => state.idle.manager = Some(m),
        Err(e) => eprintln!(
            "pikko-shell: no output power control here ({e}); the screens can't be turned off"
        ),
    }
}

/// Registers the idle notification for `timeout` (`None`: none), in place
/// of the one registered now.
pub fn set_timeout(state: &mut State, timeout: Option<Duration>) {
    if let Some(old) = state.idle.notification.take() {
        old.destroy();
    }
    state.idle.generation += 1;
    let (Some(timeout), Some(notifier), Some(seat), Some(qh)) = (
        timeout,
        state.idle.notifier.as_ref(),
        state.seat.as_ref(),
        state.idle.qh.as_ref(),
    ) else {
        return;
    };
    let ms = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
    state.idle.notification =
        Some(notifier.get_idle_notification(ms, seat, qh, state.idle.generation));
}

/// Registers the generic idle watch `id` for `timeout_ms` (`0`: none), in
/// place of that id's earlier one. Reported as `Idled { id }` and
/// `Resumed { id }`; separate from [`set_timeout`].
pub fn watch(state: &mut State, id: u32, timeout_ms: u32) {
    if let Some(old) = state.idle.watches.remove(&id) {
        old.destroy();
    }
    state.idle.watch_generation += 1;
    let (true, Some(notifier), Some(seat), Some(qh)) = (
        timeout_ms > 0,
        state.idle.notifier.as_ref(),
        state.seat.as_ref(),
        state.idle.qh.as_ref(),
    ) else {
        return;
    };
    let notification =
        notifier.get_idle_notification(timeout_ms, seat, qh, (id, state.idle.watch_generation));
    state.idle.watches.insert(id, notification);
}

/// Every output's power: off, or back on.
pub fn screen_power(state: &mut State, on: bool) {
    state.idle.off = !on;
    if on {
        for (_, control) in state.idle.controls.drain() {
            control.set_mode(zwlr_output_power_v1::Mode::On);
            control.destroy();
        }
        // Outputs with no control of ours (their state was lost, or it is
        // a wake from sleep) are switched on explicitly too: a screen the
        // compositor still holds dark would otherwise stay dark.
        if let (Some(manager), Some(qh)) = (state.idle.manager.as_ref(), state.idle.qh.as_ref()) {
            for output in state.outputs.values() {
                let control = manager.get_output_power(output, qh, output.id());
                control.set_mode(zwlr_output_power_v1::Mode::On);
                control.destroy();
            }
        }
        return;
    }
    let (Some(manager), Some(qh)) = (state.idle.manager.as_ref(), state.idle.qh.as_ref()) else {
        return;
    };
    for output in state.outputs.values() {
        let control = state
            .idle
            .controls
            .entry(output.id())
            .or_insert_with(|| manager.get_output_power(output, qh, output.id()));
        control.set_mode(zwlr_output_power_v1::Mode::Off);
    }
}

/// An output plugged in while the screens are off goes off too.
pub fn output_added(state: &mut State, output: &wayland_client::protocol::wl_output::WlOutput) {
    if !state.idle.off {
        return;
    }
    let (Some(manager), Some(qh)) = (state.idle.manager.as_ref(), state.idle.qh.as_ref()) else {
        return;
    };
    let control = state
        .idle
        .controls
        .entry(output.id())
        .or_insert_with(|| manager.get_output_power(output, qh, output.id()));
    control.set_mode(zwlr_output_power_v1::Mode::Off);
}

/// An output went: its control goes with it.
pub fn output_gone(state: &mut State, output: &ObjectId) {
    if let Some(control) = state.idle.controls.remove(output) {
        control.destroy();
    }
}

impl Dispatch<ExtIdleNotifierV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ExtIdleNotifierV1,
        _: ext_idle_notifier_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtIdleNotificationV1, u64> for State {
    fn event(
        state: &mut Self,
        _: &ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        generation: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if *generation != state.idle.generation {
            return;
        }
        match event {
            ext_idle_notification_v1::Event::Idled => state.emit(WlEvent::Idle(true)),
            ext_idle_notification_v1::Event::Resumed => state.emit(WlEvent::Idle(false)),
            _ => {}
        }
    }
}

impl Dispatch<ExtIdleNotificationV1, (u32, u64)> for State {
    fn event(
        state: &mut Self,
        notification: &ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        (id, _): &(u32, u64),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // Only the notification registered for this id now counts.
        if state.idle.watches.get(id) != Some(notification) {
            return;
        }
        match event {
            ext_idle_notification_v1::Event::Idled => state.emit(WlEvent::Idled { id: *id }),
            ext_idle_notification_v1::Event::Resumed => state.emit(WlEvent::Resumed { id: *id }),
            _ => {}
        }
    }
}

impl Dispatch<ZwlrOutputPowerManagerV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ZwlrOutputPowerManagerV1,
        _: zwlr_output_power_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrOutputPowerV1, ObjectId> for State {
    fn event(
        state: &mut Self,
        control: &ZwlrOutputPowerV1,
        event: zwlr_output_power_v1::Event,
        output: &ObjectId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // Another client holds the output's power (or it can't be
        // switched): drop the control; the screens stay as they are.
        if let zwlr_output_power_v1::Event::Failed = event
            && state.idle.controls.get(output) == Some(control)
            && let Some(c) = state.idle.controls.remove(output)
        {
            c.destroy();
        }
    }
}
