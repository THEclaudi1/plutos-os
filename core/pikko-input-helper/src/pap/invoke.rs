//! Named actions (Task 17): agentd's `PapInvoke` done by the app that owns
//! the node, and input only as the risk rules allow when it can't be.
//!
//! - A node from a native source: the verb goes to that source as a
//!   `pb::Invoke` with a wall-clock deadline (`now + timeout_ms`), and the
//!   helper waits `timeout_ms` for the answer. `wait_for` is the helper's
//!   own to check; it is never sent to the app. A request id is used once
//!   and never sent again, with a fresh deadline or otherwise.
//! - A node the AT-SPI bridge read: no invoke and no wait; straight to the
//!   fallback.
//! - The fallback:
//!   - send, delete and spend never fall back: the student finishes them;
//!   - after an invoke that wasn't answered, a change answers that it may
//!     or may not have happened: it is never done again by input;
//!   - otherwise (read, or a press on a bridge node) the verb's shortcut if
//!     it has one, else a press at the node's centre through `perform`,
//!     unless the student has used the mouse or keyboard since the action
//!     began (then it pauses).
//! - Nothing is ever done in a see-only part but scrolling, and no input
//!   lands in a see-only part or a Settings window ([`input_refusal`],
//!   which `perform` asks for every click and keystroke).
//!
//! The risk is the higher of the app's and Plutos's own reading of the
//! verb's words (`plutos_risk`): an app can't make a send look like a save.

use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use pap_schema::pb;
use pap_tree::{Action, Mirror, Node, ParamSpec, Risk, States};
use pikko_agent::computer::bench::Fallback;
use pikko_agent::computer::helper::INPUT_CUT_SHORT;
use pikko_agent::computer::pap::{PapInvoke, PapInvokeOutcome};
use pikko_agent::computer::rules::{
    CANT_DO_THAT, SETTINGS_APP, only_scrolls, path_to, plutos_risk, standard_verb,
};
pub use pikko_agent::computer::rules::{SEE_ONLY_WORDS, SETTINGS_WORDS};
use pikko_agent::computer::{HelperError, Point};
use serde_json::Value;

use super::desktop::{Desktop, NodeOrigin, SourceRef};
use super::ids::{FIRST_ID_HIGH, FIRST_ID_LOW, MAX_ID, boot_random};
use super::interim::{InvokeError, SharedSources, Sources, window_sources};
use crate::pikko::windows::CompWindow;

/// What a change that wasn't answered in time says.
pub const TIMED_OUT: &str = "It didn't answer in time; it may or may not have happened.";
/// What a send, delete or spend that wasn't answered in time says.
pub const LATE_HAND_OVER: &str = "It didn't answer in time, so it may or may not have happened. \
     Please check, and finish it yourself if it's still needed.";
/// What a send, delete or spend on a node the bridge read says.
pub const BRIDGE_HAND_OVER: &str =
    "This needs you: this app can't do it for me, and I never send, delete or pay by clicking.";
const PASSWORD: &str = "This needs you: This is a password box.";
const NOT_FOUND: &str = "I can't find that on screen.";
const MORE_THAN_ONE: &str = "More than one window can do that, so I didn't guess which.";
const BAD_PARAMS: &str = "The action's details aren't written correctly.";
const BUSY: &str = "The app is busy, so I didn't do it.";
const APP_REFUSED: &str = "The app didn't do it.";
const APP_FAILED: &str = "The app couldn't do it.";

/// What `invoke` needs from the live helper (a recording stand-in in the
/// tests).
#[async_trait]
pub trait InvokeEnv: Send + Sync {
    /// Wall-clock milliseconds since 1970: the invoke's deadline is this
    /// plus its timeout.
    fn now_unix_ms(&self) -> u64;
    /// The student used the mouse or keyboard since `t`.
    async fn user_active_since(&self, t: Instant) -> Result<bool, HelperError>;
    /// Presses node `id` (a desktop id) at its centre, through `perform`
    /// (which refuses a see-only part, a Settings window and Plutos's own
    /// surfaces).
    async fn press_node(&self, id: u64) -> Result<(), HelperError>;
    /// Presses `combo` for `src`'s window, through `perform`. False, with
    /// nothing pressed, when that window doesn't have the keyboard.
    async fn shortcut(&self, src: &SourceRef, combo: &str) -> Result<bool, HelperError>;
}

/// Invoke request ids: one counter for the helper's life, from a random
/// start in `[2^16, 2^32)`, so a late answer to another boot's request
/// never matches. Each id is used once; past 2^53 - 1 (the largest a page's
/// JSON number holds exactly) they start again at 1.
#[derive(Debug)]
pub struct RequestIds(AtomicU64);

impl Default for RequestIds {
    fn default() -> Self {
        RequestIds::new()
    }
}

impl RequestIds {
    pub fn new() -> RequestIds {
        RequestIds::starting_at(FIRST_ID_LOW + boot_random() % (FIRST_ID_HIGH - FIRST_ID_LOW))
    }

    /// Ids from `first` (tests).
    pub fn starting_at(first: u64) -> RequestIds {
        RequestIds(AtomicU64::new(first.clamp(1, MAX_ID)))
    }

    /// The next id, never 0.
    pub fn take(&self) -> u64 {
        let step = |id: u64| Some(if id >= MAX_ID { 1 } else { id + 1 });
        match self
            .0
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, step)
        {
            Ok(id) | Err(id) => id,
        }
    }
}

/// What a `PapInvoke` comes to before anything is sent or pressed.
#[derive(Debug)]
enum Plan {
    /// Send it to a native source.
    Native {
        src: SourceRef,
        node: Option<u64>,
        action: u32,
        params: Vec<pb::ParamValue>,
        risk: Risk,
        shortcut: Option<String>,
        /// The desktop node to press if it falls back (a press only).
        press: Option<u64>,
    },
    /// A press on a node the bridge read: input only.
    Bridge { risk: Risk, press: u64 },
    /// Nothing to do: the answer.
    Answer(PapInvokeOutcome),
}

fn refused(w: &str) -> Plan {
    Plan::Answer(PapInvokeOutcome::Refused(w.into()))
}

/// The params a standard verb takes.
fn standard_params(verb: &str) -> Vec<ParamSpec> {
    let spec = |name: &str, kind: pb::ParamKind| ParamSpec {
        name: name.into(),
        kind: kind as i32,
        choices: vec![],
    };
    match verb {
        "set_value" => vec![spec("value", pb::ParamKind::String)],
        "scroll_by" => vec![
            spec("dx", pb::ParamKind::Number),
            spec("dy", pb::ParamKind::Number),
        ],
        _ => vec![],
    }
}

/// `params` (a JSON object) as the values `specs` declare. An unknown name,
/// or a value of the wrong kind, is refused. With `number_as_text` a number
/// for a string is sent as text (a range or number field's `set_value`).
fn param_values(
    specs: &[ParamSpec],
    params: &Value,
    number_as_text: bool,
) -> Result<Vec<pb::ParamValue>, &'static str> {
    use pb::param_value::Value as V;
    let map = match params {
        Value::Null => return Ok(Vec::new()),
        Value::Object(m) => m,
        _ => return Err(BAD_PARAMS),
    };
    let mut out = Vec::with_capacity(map.len());
    for (name, v) in map {
        let spec = specs.iter().find(|s| &s.name == name).ok_or(BAD_PARAMS)?;
        let kind = pb::ParamKind::try_from(spec.kind).unwrap_or(pb::ParamKind::Unspecified);
        let value = match (kind, v) {
            (pb::ParamKind::String, Value::String(t)) => V::Text(t.clone()),
            (pb::ParamKind::String, Value::Number(n)) if number_as_text => V::Text(n.to_string()),
            (pb::ParamKind::OneOf, Value::String(t)) if spec.choices.contains(t) => {
                V::Text(t.clone())
            }
            (pb::ParamKind::Number, Value::Number(n)) => {
                V::Number(n.as_f64().filter(|f| f.is_finite()).ok_or(BAD_PARAMS)?)
            }
            (pb::ParamKind::Boolean, Value::Bool(b)) => V::Flag(*b),
            (pb::ParamKind::FileToken, Value::String(t)) => V::FileToken(t.clone()),
            _ => return Err(BAD_PARAMS),
        };
        out.push(pb::ParamValue {
            name: name.clone(),
            value: Some(value),
        });
    }
    Ok(out)
}

/// True when `id` or a node above it in `m` is see-only.
fn see_only(m: &Mirror, id: u64) -> bool {
    path_to(m, id)
        .iter()
        .any(|n| n.states.contains(States::SEE_ONLY))
}

/// The source that offers app verb `verb`, when exactly one does.
fn only_source<'a>(sources: &'a Sources, verb: &str) -> Result<(SourceRef, &'a Action), Plan> {
    let mut found = sources.iter().filter_map(|(&(pid, tag), s)| {
        let a = s
            .mirror
            .actions()
            .iter()
            .find(|a| a.index >= 100 && a.id == verb)?;
        Some((
            SourceRef {
                pid,
                tag,
                serial: s.serial,
            },
            a,
        ))
    });
    match (found.next(), found.next()) {
        (Some(one), None) => Ok(one),
        (None, _) => Err(refused(CANT_DO_THAT)),
        _ => Err(refused(MORE_THAN_ONE)),
    }
}

/// What `inv` comes to on the desktop and sources as they are now.
fn plan(desktop: &Desktop, sources: &Sources, inv: &PapInvoke) -> Plan {
    let verb = inv.action.as_str();
    let standard = standard_verb(verb);
    // App verbs are dotted names (as the desktop only lists those).
    if standard.is_none() && !verb.contains('.') {
        return refused(CANT_DO_THAT);
    }
    let Some(id) = inv.node else {
        // An app verb with no node: the one source that has it.
        if standard.is_some() {
            return refused(CANT_DO_THAT);
        }
        let (src, desc) = match only_source(sources, verb) {
            Ok(found) => found,
            Err(p) => return p,
        };
        let Some(s) = sources.get(src.pid, src.tag) else {
            return Plan::Answer(PapInvokeOutcome::Gone);
        };
        return native(&s.mirror, src, s.mirror.root_id(), None, desc, inv);
    };
    match desktop.node_origin(id) {
        NodeOrigin::Gone => Plan::Answer(PapInvokeOutcome::Gone),
        NodeOrigin::Helper => refused(CANT_DO_THAT),
        NodeOrigin::Bridge => {
            // The bridge's nodes have no app verbs, and only a press can be
            // done with input.
            if verb != "press" {
                return refused(CANT_DO_THAT);
            }
            let name = desktop.sent_node(id).map_or("", |n| n.name.as_str());
            Plan::Bridge {
                risk: plutos_risk(verb, "", name),
                press: id,
            }
        }
        NodeOrigin::Native(src, own) => {
            let Some(s) = sources
                .get(src.pid, src.tag)
                .filter(|s| s.serial == src.serial)
            else {
                return Plan::Answer(PapInvokeOutcome::Gone);
            };
            let m = &s.mirror;
            let Some(n) = m.node(own) else {
                return Plan::Answer(PapInvokeOutcome::Gone);
            };
            if !only_scrolls(verb) && see_only(m, own) {
                return refused(SEE_ONLY_WORDS);
            }
            match standard {
                Some(index) => {
                    if !n.actions.contains(&index) {
                        return refused(CANT_DO_THAT);
                    }
                    standard_native(n, src, own, index, id, inv)
                }
                None => {
                    let Some(desc) = m.actions().iter().find(|a| a.index >= 100 && a.id == verb)
                    else {
                        return refused(CANT_DO_THAT);
                    };
                    // On the window (the source's root), or a node that lists it.
                    if own != m.root_id() && !n.actions.contains(&desc.index) {
                        return refused(CANT_DO_THAT);
                    }
                    native(m, src, own, Some(n), desc, inv)
                }
            }
        }
    }
}

/// A standard verb on provider node `n` (desktop id `id`).
fn standard_native(
    n: &Node,
    src: SourceRef,
    own: u64,
    index: u32,
    id: u64,
    inv: &PapInvoke,
) -> Plan {
    let verb = inv.action.as_str();
    if n.is_secure() && verb == "set_value" {
        return Plan::Answer(PapInvokeOutcome::HandOver(PASSWORD.into()));
    }
    let params = match param_values(&standard_params(verb), &inv.params, verb == "set_value") {
        Ok(p) => p,
        Err(w) => return refused(w),
    };
    Plan::Native {
        src,
        node: Some(own),
        action: index,
        params,
        risk: plutos_risk(verb, "", &n.name),
        shortcut: None,
        press: (verb == "press").then_some(id),
    }
}

/// App verb `desc` of the source, asked on provider node `on` (its name
/// counts for the risk unless it is the window).
fn native(
    m: &Mirror,
    src: SourceRef,
    own: u64,
    on: Option<&Node>,
    desc: &Action,
    inv: &PapInvoke,
) -> Plan {
    if !only_scrolls(&desc.id) && see_only(m, own) {
        return refused(SEE_ONLY_WORDS);
    }
    let params = match param_values(&desc.params, &inv.params, false) {
        Ok(p) => p,
        Err(w) => return refused(w),
    };
    let name = on
        .filter(|n| n.id != m.root_id())
        .map_or("", |n| n.name.as_str());
    Plan::Native {
        src,
        // An app verb takes no node.
        node: None,
        action: desc.index,
        params,
        risk: desc.risk.max(plutos_risk(&desc.id, &desc.label, name)),
        shortcut: desc.shortcut.clone().filter(|s| !s.trim().is_empty()),
        press: None,
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Does `inv` (see the module docs).
pub async fn invoke(
    desktop: &Mutex<Desktop>,
    native: &SharedSources,
    ids: &RequestIds,
    env: &dyn InvokeEnv,
    inv: PapInvoke,
) -> Result<PapInvokeOutcome, HelperError> {
    let began = Instant::now();
    // The desktop first, then the sources (the order every reader takes).
    let planned = {
        let d = lock(desktop);
        let s = lock(native);
        plan(&d, &s, &inv)
    };
    let (src, node, action, params, risk, shortcut, press) = match planned {
        Plan::Answer(o) => return Ok(o),
        Plan::Bridge { risk, press } => {
            return fallback(env, began, risk, false, Some(press), None).await;
        }
        Plan::Native {
            src,
            node,
            action,
            params,
            risk,
            shortcut,
            press,
        } => (src, node, action, params, risk, shortcut, press),
    };
    // `wait_for` stays here: the app never sees it.
    let msg = pb::Invoke {
        request_id: ids.take(),
        node,
        action,
        params,
        change_id: inv.change_id.to_string(),
        deadline_unix_ms: env.now_unix_ms().saturating_add(u64::from(inv.timeout_ms)),
    };
    let sent = match lock(native).by_ref_mut(&src) {
        Some(s) => s.send_invoke(msg),
        None => return Ok(PapInvokeOutcome::Gone),
    };
    let rx = match sent {
        Ok(rx) => rx,
        Err(InvokeError::Gone) => return Ok(PapInvokeOutcome::Gone),
        // Nothing was sent.
        Err(InvokeError::Busy | InvokeError::Again) => {
            return Ok(PapInvokeOutcome::Refused(BUSY.into()));
        }
    };
    let wait = Duration::from_millis(u64::from(inv.timeout_ms));
    match tokio::time::timeout(wait, rx).await {
        Ok(Ok(r)) => Ok(match pb::InvokeStatus::try_from(r.status) {
            Ok(pb::InvokeStatus::Done) => PapInvokeOutcome::Done {
                result_seq: r.result_seq,
                undo_token: r.undo_token,
            },
            Ok(pb::InvokeStatus::Refused) => PapInvokeOutcome::Refused(APP_REFUSED.into()),
            _ => PapInvokeOutcome::Failed(APP_FAILED.into()),
        }),
        // No answer in time, or the app went while it was asked: it may or
        // may not have happened. The request is never sent again.
        _ => {
            let shortcut = shortcut.map(|c| (src, c));
            fallback(env, began, risk, true, press, shortcut).await
        }
    }
}

/// Input in place of an invoke, only as the risk rules allow (see the
/// module docs). `late` is true after an invoke that wasn't answered.
async fn fallback(
    env: &dyn InvokeEnv,
    began: Instant,
    risk: Risk,
    late: bool,
    press: Option<u64>,
    shortcut: Option<(SourceRef, String)>,
) -> Result<PapInvokeOutcome, HelperError> {
    if risk >= Risk::Send {
        let why = if late {
            LATE_HAND_OVER
        } else {
            BRIDGE_HAND_OVER
        };
        return Ok(PapInvokeOutcome::HandOver(why.into()));
    }
    if late && risk == Risk::Change {
        return Ok(PapInvokeOutcome::Failed(TIMED_OUT.into()));
    }
    if press.is_none() && shortcut.is_none() {
        return Ok(PapInvokeOutcome::Failed(TIMED_OUT.into()));
    }
    if env.user_active_since(began).await? {
        return Ok(PapInvokeOutcome::Paused);
    }
    if let Some((src, combo)) = &shortcut
        && env.shortcut(src, combo).await?
    {
        return Ok(PapInvokeOutcome::FellBack(Fallback::Shortcut));
    }
    let Some(id) = press else {
        return Ok(PapInvokeOutcome::Failed(TIMED_OUT.into()));
    };
    Ok(match env.press_node(id).await {
        Ok(()) => PapInvokeOutcome::FellBack(Fallback::Point),
        Err(HelperError::Failed(w)) if w == NOT_FOUND => PapInvokeOutcome::Gone,
        Err(HelperError::Failed(w)) if w == INPUT_CUT_SHORT => PapInvokeOutcome::Paused,
        Err(HelperError::Failed(w)) => PapInvokeOutcome::Refused(w),
        Err(e) => return Err(e),
    })
}

// ---- where input may land ---------------------------------------------------

/// The windows front to back, minimised ones left out.
fn front_to_back(windows: &[CompWindow]) -> Vec<&CompWindow> {
    let mut list: Vec<&CompWindow> = windows.iter().filter(|w| !w.minimised()).collect();
    list.sort_by_key(|w| w.stacking);
    list
}

/// The window input at `at` lands in: the front one there, or with no
/// point (keys) the focused one.
fn window_at(windows: &[CompWindow], at: Option<Point>) -> Option<&CompWindow> {
    let list = front_to_back(windows);
    match at {
        Some(p) => list.into_iter().find(|w| w.rect.contains(p)),
        None => list.into_iter().find(|w| w.focused()),
    }
}

/// Why no click or keystroke may land at `at` (screen points; None for
/// keys, which go to the focused window): a Settings window, whatever reads
/// it, or a see-only part of a window's own tree (its node, or anything
/// under it, holds the point, or has focus). None when it may.
pub fn input_refusal(
    windows: &[CompWindow],
    sources: &Sources,
    at: Option<Point>,
) -> Option<&'static str> {
    let w = window_at(windows, at)?;
    if w.app_id == SETTINGS_APP {
        return Some(SETTINGS_WORDS);
    }
    let (pid, tag) = *window_sources(sources, windows).get(&w.id)?;
    let m = &sources.get(pid, tag)?.mirror;
    let covered = see_only_nodes(m);
    if covered.is_empty() {
        return None;
    }
    let hit = match at {
        // Provider bounds are the surface's: the window's origin is added.
        Some(p) => {
            let local = Point {
                x: p.x - w.rect.x,
                y: p.y - w.rect.y,
            };
            covered.iter().any(|id| {
                m.node(*id).and_then(|n| n.bounds).is_some_and(|b| {
                    local.x >= f64::from(b.x)
                        && local.x < f64::from(b.x) + f64::from(b.w)
                        && local.y >= f64::from(b.y)
                        && local.y < f64::from(b.y) + f64::from(b.h)
                })
            })
        }
        None => m.focus().is_some_and(|f| covered.contains(&f)),
    };
    hit.then_some(SEE_ONLY_WORDS)
}

/// Every node of `m` that is see-only or under one.
fn see_only_nodes(m: &Mirror) -> HashSet<u64> {
    let mut out = HashSet::new();
    let mut seen = HashSet::new();
    let mut stack: Vec<(u64, bool)> = vec![(m.root_id(), false)];
    while let Some((id, above)) = stack.pop() {
        // A node reached twice (the tree has a cycle) is walked once.
        if !seen.insert(id) {
            continue;
        }
        let Some(n) = m.node(id) else { continue };
        let covered = above || n.states.contains(States::SEE_ONLY);
        if covered {
            out.insert(id);
        }
        stack.extend(n.children.iter().map(|c| (*c, covered)));
    }
    out
}

/// True when `src`'s window has the keyboard: its source is the one the
/// window is read from, and the window is the focused one.
pub fn source_window_focused(windows: &[CompWindow], sources: &Sources, src: &SourceRef) -> bool {
    let Some(focused) = window_at(windows, None) else {
        return false;
    };
    window_sources(sources, windows)
        .get(&focused.id)
        .is_some_and(|&(pid, tag)| {
            (pid, tag) == (src.pid, src.tag)
                && sources
                    .get(pid, tag)
                    .is_some_and(|s| s.serial == src.serial)
        })
}
