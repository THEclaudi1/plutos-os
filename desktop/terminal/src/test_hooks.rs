//! Test hooks (`--features test-hooks` only, never packaged):
//! `org.pikkoos.TerminalTest1` at `/org/pikkoos/TerminalTest1` on the
//! Terminal's D-Bus name. Rig tests read the state and write to a pane's pty.
//!
//! `State() -> s` is JSON and defines every field the later tasks assert;
//! later tasks fill fields and add none. The window it describes is the
//! active one. Panes are numbered in tab order, from 0.

use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{gio, glib};
use serde_json::{Value, json};
use vte4::prelude::*;

use crate::app::Ctx;

pub const PATH: &str = "/org/pikkoos/TerminalTest1";
pub const INTERFACE: &str = "org.pikkoos.TerminalTest1";

const XML: &str = r#"<node>
  <interface name="org.pikkoos.TerminalTest1">
    <method name="State"><arg name="json" type="s" direction="out"/></method>
    <method name="Feed">
      <arg name="pane" type="u" direction="in"/>
      <arg name="bytes" type="ay" direction="in"/>
    </method>
    <method name="LinkAt">
      <arg name="pane" type="u" direction="in"/>
      <arg name="col" type="u" direction="in"/>
      <arg name="row" type="u" direction="in"/>
      <arg name="uri" type="s" direction="out"/>
    </method>
    <method name="Search"><arg name="json" type="s" direction="out"/></method>
    <method name="Integration"><arg name="json" type="s" direction="out"/></method>
    <method name="Extras"><arg name="json" type="s" direction="out"/></method>
    <method name="Do">
      <arg name="action" type="s" direction="in"/>
      <arg name="arg" type="s" direction="in"/>
      <arg name="result" type="s" direction="out"/>
    </method>
    <method name="ForceAtPrompt"><arg name="pane" type="u" direction="in"/></method>
  </interface>
</node>"#;

pub fn register(
    ctx: &Rc<Ctx>,
    conn: &gio::DBusConnection,
) -> Result<gio::RegistrationId, glib::Error> {
    let node = gio::DBusNodeInfo::for_xml(XML)?;
    let iface = node
        .lookup_interface(INTERFACE)
        .expect("the interface is in XML");
    let ctx = ctx.clone();
    conn.register_object(PATH, &iface)
        .method_call(move |_, _, _, _, method, params, invocation| match method {
            "State" => {
                let json = state(&ctx).to_string();
                invocation.return_value(Some(&(json,).to_variant()));
            }
            "Feed" => match params.get::<(u32, Vec<u8>)>() {
                Some((pane, bytes)) => match nth_pane(&ctx, pane) {
                    Some(p) => {
                        p.feed_child(&bytes);
                        invocation.return_value(None);
                    }
                    None => bad(invocation, "no such pane"),
                },
                None => bad(invocation, "bad arguments"),
            },
            "LinkAt" => match params.get::<(u32, u32, u32)>() {
                Some((pane, col, row)) => match nth_pane(&ctx, pane) {
                    Some(p) => {
                        let uri = p.link_at_cell(col as i64, row as i64).unwrap_or_default();
                        invocation.return_value(Some(&(uri,).to_variant()));
                    }
                    None => bad(invocation, "no such pane"),
                },
                None => bad(invocation, "bad arguments"),
            },
            "Search" => {
                let json = search(&ctx).to_string();
                invocation.return_value(Some(&(json,).to_variant()));
            }
            "Integration" => {
                let json = integration(&ctx).to_string();
                invocation.return_value(Some(&(json,).to_variant()));
            }
            "Extras" => {
                let json = extras(&ctx).to_string();
                invocation.return_value(Some(&(json,).to_variant()));
            }
            "Do" => match params.get::<(String, String)>() {
                Some((action, arg)) => {
                    let r = do_action(&ctx, &action, &arg);
                    invocation.return_value(Some(&(r,).to_variant()));
                }
                None => bad(invocation, "bad arguments"),
            },
            "ForceAtPrompt" => match params.get::<(u32,)>() {
                Some((pane,)) => match nth_pane(&ctx, pane) {
                    Some(p) => {
                        p.force_at_prompt();
                        invocation.return_value(None);
                    }
                    None => bad(invocation, "no such pane"),
                },
                None => bad(invocation, "bad arguments"),
            },
            _ => invocation.return_dbus_error(
                "org.freedesktop.DBus.Error.UnknownMethod",
                &format!("no method {method}"),
            ),
        })
        .build()
}

fn bad(invocation: gio::DBusMethodInvocation, msg: &str) {
    invocation.return_dbus_error("org.freedesktop.DBus.Error.InvalidArgs", msg);
}

fn nth_pane(ctx: &Ctx, n: u32) -> Option<Rc<crate::pane::Pane>> {
    ctx.active_window()?.all_panes().get(n as usize).cloned()
}

fn search(ctx: &Ctx) -> Value {
    let Some(tab) = ctx.active_window().and_then(|w| w.current_tab()) else {
        return json!({"open": false});
    };
    let (open, query, found, wrapped) = tab.search.status();
    let selected = tab
        .focused_pane()
        .and_then(|p| p.term.text_selected(vte4::Format::Text))
        .map(|s| s.to_string())
        .unwrap_or_default();
    json!({"open": open, "query": query, "found": found, "wrapped": wrapped, "selected": selected})
}

/// What `State` has no field for: each finished command's exit code and time,
/// and whether the last typed line came back cut.
fn integration(ctx: &Ctx) -> Value {
    let Some(p) = ctx
        .active_window()
        .and_then(|w| w.current_tab())
        .and_then(|t| t.focused_pane())
    else {
        return json!({"records": []});
    };
    let blocks: Vec<Value> = p
        .marks
        .book
        .borrow()
        .blocks()
        .iter()
        .map(|b| {
            json!({
                "prompt": b.prompt, "exit": b.exit, "millis": b.millis,
                "command": b.command, "cwd": b.cwd, "branch": b.branch,
                "is_command": b.is_command(),
            })
        })
        .collect();
    // The older field, kept for the tests that read it.
    let records: Vec<Value> = blocks
        .iter()
        .map(|b| json!({"prompt": b["prompt"], "exit": b["exit"], "millis": b["millis"]}))
        .collect();
    let (folder, branch, mode) = p.input.info();
    let fix = p.fix.info().map(|f| {
        json!({
            "text": f.text, "command": f.command, "explain_shown": f.explain_shown,
            "sends": f.sends, "buttons": f.buttons,
        })
    });
    let selected = p.marks.book.borrow().selected_index();
    json!({
        "records": records,
        "blocks": blocks,
        "selected": selected,
        "fix": fix,
        "input": {"folder": folder, "branch": branch, "mode": mode},
        "last_line_truncated": p.marks.last_truncated.get(),
    })
}

/// Tabs, the saved-commands panel, block headers and the ghost suggestion.
fn extras(ctx: &Ctx) -> Value {
    let Some(w) = ctx.active_window() else {
        return json!({"tabs": []});
    };
    let titles: Vec<String> = w.tabs().iter().map(|t| t.title()).collect();
    let current = w.notebook.current_page();
    let saved: Vec<Value> = ctx
        .config
        .borrow()
        .saved_list()
        .iter()
        .map(|s| json!({"id": s.id, "name": s.name, "command": s.command}))
        .collect();
    let (shown, open) = match w.saved_panel() {
        Some(p) => (p.shown(), w.saved_open()),
        None => (Vec::new(), false),
    };
    let pane = w.current_tab().and_then(|t| t.focused_pane());
    let (headers, ghost, collapsed): (Vec<Value>, Option<String>, Vec<bool>) = match &pane {
        Some(p) => (
            p.header_words()
                .into_iter()
                .map(|(id, words)| json!({"id": id, "words": words}))
                .collect(),
            p.ghost_text(),
            p.marks
                .book
                .borrow()
                .blocks()
                .iter()
                .filter(|b| b.is_command())
                .map(|b| b.collapsed)
                .collect(),
        ),
        None => (Vec::new(), None, Vec::new()),
    };
    json!({
        "tabs": titles, "current": current, "saved": saved, "saved_shown": shown,
        "saved_open": open, "headers": headers, "ghost": ghost, "collapsed": collapsed,
        "history_len": ctx.history.borrow().len(),
    })
}

/// Drives what a click would: each action calls the same function the button does.
fn do_action(ctx: &Rc<Ctx>, action: &str, arg: &str) -> String {
    let Some(w) = ctx.active_window() else {
        return "no window".into();
    };
    let pane = w.current_tab().and_then(|t| t.focused_pane());
    let parts: Vec<&str> = arg.split('\t').collect();
    let by_name = |name: &str| {
        ctx.config
            .borrow()
            .saved_list()
            .iter()
            .find(|s| s.name == name)
            .map(|s| s.id)
    };
    match action {
        "new_tab" => w.new_tab_here(None),
        "close_tab" => {
            if let Some(t) = w.current_tab() {
                w.close_tab(&t);
            }
        }
        "move_tab" => w.move_tab(arg.parse().unwrap_or(0)),
        "toggle_saved" => w.toggle_saved(),
        "search_saved" => {
            if let Some(p) = w.saved_panel() {
                p.set_query(arg);
            }
        }
        "save" => {
            if let [name, cmd] = parts[..] {
                return match crate::saved_ui::save_command(ctx, name, cmd) {
                    Ok(_) => "ok".into(),
                    Err(e) => e,
                };
            }
            return "need name and command".into();
        }
        "save_block" => {
            let cmd = pane.as_ref().and_then(|p| {
                let book = p.marks.book.borrow();
                book.target().map(|i| book.blocks()[i].command.clone())
            });
            return match cmd {
                Some(c) => match crate::saved_ui::save_command(ctx, arg, &c) {
                    Ok(_) => "ok".into(),
                    Err(e) => e,
                },
                None => "no block".into(),
            };
        }
        "edit_saved" => {
            if let ([_, name, cmd], Some(id)) = (&parts[..], by_name(parts[0])) {
                return match crate::saved_ui::update_command(ctx, id, name, cmd) {
                    Ok(()) => "ok".into(),
                    Err(e) => e,
                };
            }
            return "no such saved command".into();
        }
        "delete_saved" => {
            return match by_name(arg) {
                Some(id) => match crate::saved_ui::delete_command(ctx, id) {
                    Ok(()) => "ok".into(),
                    Err(e) => e,
                },
                None => "no such saved command".into(),
            };
        }
        "run_saved" => match by_name(arg) {
            Some(id) => w.run_saved(id),
            None => return "no such saved command".into(),
        },
        "select_block" => {
            if let (Some(p), Ok(i)) = (&pane, arg.parse::<usize>()) {
                let id = p.marks.book.borrow().blocks().get(i).map(|b| b.id);
                if let Some(id) = id {
                    p.select_block_id(id);
                }
            }
        }
        "fold" => {
            if let Some(p) = &pane {
                p.toggle_fold();
            }
        }
        _ => return format!("no action {action}"),
    }
    "ok".into()
}

fn state(ctx: &Ctx) -> Value {
    let Some(w) = ctx.active_window() else {
        return json!({"tabs": 0, "panes": 0});
    };
    let panes = w.all_panes();
    let focused = w.current_tab().and_then(|t| t.focused_pane());
    let (marks, last_line, commands_run) = match &focused {
        Some(p) => (
            p.mark_lines(),
            p.marks.last_line.borrow().clone(),
            p.marks.commands_run.get(),
        ),
        None => (Vec::new(), String::new(), 0),
    };
    let (rows, cols) = match &focused {
        Some(p) => (p.rows(), p.term.column_count()),
        None => (Vec::new(), 0),
    };
    // The bar of the focused pane, and every pane's (a broadcast can warn in several).
    let bar_json = |p: &crate::pane::Pane| {
        p.bar.info().map(|b| {
            json!({
                "kind": match b.kind {
                    crate::danger_bar::BarKind::Line => "line",
                    crate::danger_bar::BarKind::Paste => "paste",
                },
                "title": b.title, "plain": b.plain, "text": b.text, "buttons": b.buttons,
            })
        })
    };
    let bar = focused
        .as_ref()
        .and_then(|p| bar_json(p))
        .unwrap_or(Value::Null);
    let bars: Vec<Value> = panes
        .iter()
        .map(|p| bar_json(p).unwrap_or(Value::Null))
        .collect();
    let card_json = |p: &crate::pane::Pane| {
        p.card.info().map(|c| {
            json!({
                "state": c.state, "tag": c.tag, "command": c.command, "parts": c.parts,
                "warning": c.warning, "message": c.message, "buttons": c.buttons,
            })
        })
    };
    let card = focused
        .as_ref()
        .and_then(|p| card_json(p))
        .unwrap_or(Value::Null);
    json!({
        "card": card,
        "bars": bars,
        "tabs": w.tabs().len(),
        "panes": panes.len(),
        "rows": rows,
        "cols": cols,
        "last_title": ctx.last_title.borrow().clone(),
        "pids": panes.iter().map(|p| p.pid()).collect::<Vec<_>>(),
        "decorated": w.win.is_decorated(),
        // Task 18 fills these four; Tasks 19 and 20 the rest.
        "integration": panes.iter().map(|p| p.integration_active()).collect::<Vec<_>>(),
        "marks": marks,
        "last_line": last_line,
        "commands_run": commands_run,
        "pty_bytes_fed": ctx.pty_bytes_fed.get(),
        "guard_timeouts": ctx.guard_timeouts.get(),
        "broadcast": w.current_tab().is_some_and(|t| t.broadcasting()),
        "bar": bar,
    })
}
