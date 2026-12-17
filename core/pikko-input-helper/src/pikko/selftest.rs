//! `pikko-input-helper --selftest` on the Pikko desktop, after the display
//! check: lists every window the compositor reports, says which AT-SPI app
//! draws it, and whether it would be `read` or `hidden whole` (and why), with
//! element counts. It reads only: nothing is captured, clicked or typed. It
//! turns the accessibility switch on while it looks and puts it back.

use std::time::{Duration, Instant};

use pikko_agent::computer::{NeverShow, Rect};

use super::a11y_switch::{A11ySwitch, ZbusA11yStatus};
use super::atspi::{AtspiApp, AtspiRead, AtspiTree, ZbusAtspi};
use super::toplevels;
use super::windows::{CompWindow, match_windows, proc_scope_app_id, to_listed};
use crate::logic::window_id;
use crate::walk::{AppCtx, Budget, Tree, hidden_whole_app, hide_unread_windows, read_app};

const NODE_BUDGET: usize = 20_000;
const READ_TIME: Duration = Duration::from_secs(5);

/// Prints the report; false if the window list itself couldn't be read.
pub fn run(display: &std::path::Path, never_show: &NeverShow) -> bool {
    let windows = match toplevels::snapshot(display) {
        Ok(w) => w,
        Err(e) => {
            println!("windows: problem. {e}");
            return false;
        }
    };
    println!("windows: {}", windows.len());

    // The accessibility switch stays on for the whole look (R16).
    let status = ZbusA11yStatus::connect();
    let _switch = match &status {
        Ok(s) => Some(A11ySwitch::on(s)),
        Err(e) => {
            println!("accessibility switch: not changed ({e})");
            None
        }
    };

    let reader = ZbusAtspi::connect();
    let mut tree = match reader {
        Ok(r) => Some(AtspiTree::new(r, windows.clone())),
        Err(e) => {
            println!("accessibility bus: {e:?}");
            None
        }
    };
    let apps: Vec<AtspiApp> = tree.as_mut().and_then(AtspiTree::apps).unwrap_or_default();
    println!("accessibility apps: {}", apps.len());

    let (matches, _) = match_windows(&windows, &apps, &proc_scope_app_id);
    let screens = [union(&windows)];

    for w in &windows {
        let app = matches
            .iter()
            .find(|m| m.window == w.id)
            .map(|m| &apps[m.app]);
        let started = Instant::now();
        let verdict = verdict(w, app, tree.as_mut(), &windows, never_show, &screens);
        println!(
            "window \"{}\" app {} ({} ms): {verdict}",
            w.title,
            label(&w.app_id),
            started.elapsed().as_millis()
        );
    }
    println!("selftest done");
    true
}

fn label(app_id: &str) -> &str {
    if app_id.is_empty() {
        "(no app id)"
    } else {
        app_id
    }
}

fn union(windows: &[CompWindow]) -> Rect {
    let (mut right, mut bottom) = (1.0_f64, 1.0_f64);
    for w in windows {
        right = right.max(w.rect.x + w.rect.width);
        bottom = bottom.max(w.rect.y + w.rect.height);
    }
    Rect {
        x: 0.0,
        y: 0.0,
        width: right,
        height: bottom,
    }
}

fn verdict<R: AtspiRead>(
    w: &CompWindow,
    app: Option<&AtspiApp>,
    tree: Option<&mut AtspiTree<R>>,
    all: &[CompWindow],
    never_show: &NeverShow,
    screens: &[Rect],
) -> String {
    if hidden_whole_app(&w.app_id, never_show) {
        return "hidden whole (on the never-show list)".into();
    }
    let (Some(app), Some(tree)) = (app, tree) else {
        return "hidden whole (no accessibility app could be matched to this window)".into();
    };
    tree.begin_read(all.to_vec());
    // `apps` fills the process-id table the tree needs for frames.
    let _ = tree.apps();
    let Some((_, roots)) = tree.read(&app.root) else {
        return "hidden whole (the app didn't answer)".into();
    };
    let pid = app.pid.unwrap_or(w.pid);
    let ctx = AppCtx {
        pid,
        bundle: &w.app_id,
        never_show,
        screens,
        max_depth: 64,
        list: true,
    };
    let mut budget = Budget {
        nodes_left: NODE_BUDGET,
        deadline: Some(Instant::now() + READ_TIME),
    };
    let read = read_app(tree, &roots, &ctx, &mut budget);
    let mine: Vec<&CompWindow> = all.iter().filter(|o| matches_same_app(o, w)).collect();
    let listed: Vec<_> = mine.iter().map(|o| to_listed(o, "")).collect();
    let refs: Vec<_> = listed.iter().collect();
    let hidden = hide_unread_windows(&refs, &read.surfaces, &[]);
    if hidden.iter().any(|e| e.id == window_id(w.pid, w.id)) {
        return format!(
            "hidden whole (not completely readable; {} surfaces, {} elements seen)",
            read.surfaces.len(),
            read.elements.len()
        );
    }
    let secure = read.elements.iter().filter(|e| e.secure).count();
    format!(
        "read ({} elements, {} secure, {} surfaces)",
        read.elements.len(),
        secure,
        read.surfaces.len()
    )
}

fn matches_same_app(a: &CompWindow, b: &CompWindow) -> bool {
    a.pid == b.pid && a.app_id == b.app_id
}
