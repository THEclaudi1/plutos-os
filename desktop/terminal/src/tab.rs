//! One tab: a tree of `gtk::Paned` holding panes, and the search bar.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gtk4::prelude::*;
use gtk4::{glib, pango};
use pikko_apps_core::term::profiles::Profile;
use vte4::prelude::*;

use crate::pane::Pane;
use crate::search::SearchBar;
use crate::window::Window;

#[derive(Clone, Copy, Debug)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

pub struct Tab {
    /// The notebook page: the search bar over the pane tree.
    pub root: gtk4::Box,
    /// What the notebook shows as this tab's label.
    pub tab_widget: gtk4::Box,
    label: gtk4::Label,
    /// "Type into every pane in this tab" (Ctrl+Shift+B).
    broadcast: Cell<bool>,
    banner: gtk4::Label,
    body: gtk4::Box,
    pub panes: RefCell<Vec<Rc<Pane>>>,
    focused: RefCell<Weak<Pane>>,
    pub search: Rc<SearchBar>,
    window: Weak<Window>,
}

impl Tab {
    pub fn new(window: &Rc<Window>, profile: &Profile, cwd: Option<&str>) -> Rc<Tab> {
        let tab = Rc::new_cyclic(|me: &Weak<Tab>| {
            let m = me.clone();
            let search =
                SearchBar::new(Box::new(move || m.upgrade().and_then(|t| t.focused_pane())));
            let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
            root.append(&search.root);
            let banner = crate::broadcast::banner();
            root.append(&banner);
            let body = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
            body.set_hexpand(true);
            body.set_vexpand(true);
            root.append(&body);

            let label = gtk4::Label::new(Some("Terminal"));
            label.set_ellipsize(pango::EllipsizeMode::End);
            label.set_max_width_chars(24);
            label.set_hexpand(true);
            let close = gtk4::Button::from_icon_name("window-close-symbolic");
            close.add_css_class("flat");
            close.set_tooltip_text(Some("Close tab (Ctrl+Shift+W)"));
            close.update_property(&[gtk4::accessible::Property::Label("Close tab")]);
            let tab_widget = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
            tab_widget.append(&label);
            tab_widget.append(&close);
            let m = me.clone();
            close.connect_clicked(move |_| {
                if let Some(t) = m.upgrade()
                    && let Some(w) = t.window.upgrade()
                {
                    w.close_tab(&t);
                }
            });
            Tab {
                root,
                tab_widget,
                label,
                broadcast: Cell::new(false),
                banner,
                body,
                panes: RefCell::new(Vec::new()),
                focused: RefCell::new(Weak::new()),
                search,
                window: Rc::downgrade(window),
            }
        });
        let pane = Pane::new(&window.ctx, profile, cwd, window.zoom());
        tab.body.append(&pane.root);
        tab.add_pane(&pane);
        pane.term.grab_focus();
        tab
    }

    pub fn focused_pane(&self) -> Option<Rc<Pane>> {
        self.focused
            .borrow()
            .upgrade()
            .or_else(|| self.panes.borrow().first().cloned())
    }

    fn add_pane(self: &Rc<Self>, pane: &Rc<Pane>) {
        self.panes.borrow_mut().push(pane.clone());
        *self.focused.borrow_mut() = Rc::downgrade(pane);

        let focus = gtk4::EventControllerFocus::new();
        let (t, p) = (Rc::downgrade(self), Rc::downgrade(pane));
        focus.connect_enter(move |_| {
            if let (Some(t), Some(p)) = (t.upgrade(), p.upgrade()) {
                *t.focused.borrow_mut() = Rc::downgrade(&p);
                t.sync_title();
            }
        });
        pane.term.add_controller(focus);

        let (t, p) = (Rc::downgrade(self), Rc::downgrade(pane));
        pane.term.connect_window_title_notify(move |term| {
            let title = term
                .window_title()
                .map(|s| s.to_string())
                .unwrap_or_default();
            if let (Some(t), Some(p)) = (t.upgrade(), p.upgrade()) {
                if !title.is_empty()
                    && let Some(w) = t.window.upgrade()
                {
                    *w.ctx.last_title.borrow_mut() = title;
                }
                let is_focused = t
                    .focused
                    .borrow()
                    .upgrade()
                    .is_some_and(|f| Rc::ptr_eq(&f, &p));
                if is_focused {
                    t.sync_title();
                }
            }
        });

        // While broadcast is on, a key typed here is typed in every other pane.
        let (t, p) = (Rc::downgrade(self), Rc::downgrade(pane));
        *pane.peers.borrow_mut() = Some(Box::new(move || match (t.upgrade(), p.upgrade()) {
            (Some(t), Some(p)) if t.broadcast.get() => t
                .panes
                .borrow()
                .iter()
                .filter(|q| !Rc::ptr_eq(q, &p))
                .cloned()
                .collect(),
            _ => Vec::new(),
        }));

        let (t, p) = (Rc::downgrade(self), Rc::downgrade(pane));
        *pane.on_exit.borrow_mut() = Some(Box::new(move || {
            if let (Some(t), Some(p)) = (t.upgrade(), p.upgrade()) {
                t.close_pane(&p);
            }
        }));
    }

    pub fn title(&self) -> String {
        self.focused_pane()
            .and_then(|p| p.term.window_title())
            .map(|s| s.to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Terminal".into())
    }

    pub fn broadcasting(&self) -> bool {
        self.broadcast.get()
    }

    /// Ctrl+Shift+B.
    pub fn toggle_broadcast(&self) {
        let on = !self.broadcast.get();
        self.broadcast.set(on);
        self.banner.set_visible(on);
        self.sync_title();
    }

    pub fn sync_title(&self) {
        let title = self.title();
        // The tab says so too, so it is obvious from the strip.
        if self.broadcast.get() {
            self.label.set_text(&format!("[Broadcast] {title}"));
        } else {
            self.label.set_text(&title);
        }
        if let Some(w) = self.window.upgrade() {
            w.title_changed(self, &title);
        }
    }

    /// Puts a new pane beside the focused one (same folder, same profile).
    pub fn split(self: &Rc<Self>, orientation: gtk4::Orientation) {
        let Some(old_pane) = self.focused_pane() else {
            return;
        };
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let profile = window.ctx.profile(Some(old_pane.profile_id()));
        let cwd = old_pane.cwd();
        let new = Pane::new(&window.ctx, &profile, cwd.as_deref(), window.zoom());

        let old = old_pane.root.clone();
        let paned = gtk4::Paned::new(orientation);
        paned.set_hexpand(true);
        paned.set_vexpand(true);
        paned.set_resize_start_child(true);
        paned.set_resize_end_child(true);
        paned.set_shrink_start_child(false);
        paned.set_shrink_end_child(false);

        if let Some(parent) = old.parent() {
            if let Some(pp) = parent.downcast_ref::<gtk4::Paned>() {
                let is_start = pp.start_child().as_ref() == Some(old.upcast_ref::<gtk4::Widget>());
                if is_start {
                    pp.set_start_child(None::<&gtk4::Widget>);
                    pp.set_start_child(Some(&paned));
                } else {
                    pp.set_end_child(None::<&gtk4::Widget>);
                    pp.set_end_child(Some(&paned));
                }
            } else {
                self.body.remove(&old);
                self.body.append(&paned);
            }
        }
        paned.set_start_child(Some(&old));
        paned.set_end_child(Some(&new.root));

        // Half and half once the new paned has a size.
        let done = std::cell::Cell::new(false);
        paned.add_tick_callback(move |p, _| {
            if done.get() {
                return glib::ControlFlow::Break;
            }
            let size = if p.orientation() == gtk4::Orientation::Horizontal {
                p.width()
            } else {
                p.height()
            };
            if size > 1 {
                p.set_position(size / 2);
                done.set(true);
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });

        self.add_pane(&new);
        new.term.grab_focus();
    }

    pub fn close_pane(self: &Rc<Self>, pane: &Rc<Pane>) {
        let left = {
            let mut panes = self.panes.borrow_mut();
            panes.retain(|p| !Rc::ptr_eq(p, pane));
            panes.len()
        };
        if left == 0 {
            if let Some(w) = self.window.upgrade() {
                w.close_tab(self);
            }
            return;
        }
        let root = pane.root.clone();
        let Some(parent) = root.parent() else { return };
        let mut next_root: Option<gtk4::Widget> = None;
        if let Some(pp) = parent.downcast_ref::<gtk4::Paned>() {
            let start = pp.start_child();
            let end = pp.end_child();
            let sibling = if start.as_ref() == Some(root.upcast_ref::<gtk4::Widget>()) {
                end
            } else {
                start
            };
            pp.set_start_child(None::<&gtk4::Widget>);
            pp.set_end_child(None::<&gtk4::Widget>);
            if let (Some(sib), Some(gp)) = (sibling, pp.parent()) {
                if let Some(g) = gp.downcast_ref::<gtk4::Paned>() {
                    let is_start =
                        g.start_child().as_ref() == Some(pp.upcast_ref::<gtk4::Widget>());
                    if is_start {
                        g.set_start_child(Some(&sib));
                    } else {
                        g.set_end_child(Some(&sib));
                    }
                } else {
                    self.body.remove(pp);
                    self.body.append(&sib);
                }
                next_root = Some(sib);
            }
        } else {
            self.body.remove(&root);
        }
        let next = next_root.and_then(|sib| {
            self.panes
                .borrow()
                .iter()
                .find(|p| {
                    let w = p.root.upcast_ref::<gtk4::Widget>();
                    *w == sib || w.is_ancestor(&sib)
                })
                .cloned()
        });
        if let Some(n) = next.or_else(|| self.panes.borrow().first().cloned()) {
            *self.focused.borrow_mut() = Rc::downgrade(&n);
            n.term.grab_focus();
        }
    }

    /// Alt+arrows: the pane nearest in that direction that overlaps this one.
    pub fn move_focus(&self, dir: Dir) {
        let Some(cur) = self.focused_pane() else {
            return;
        };
        let Some(c) = cur.root.compute_bounds(&self.body) else {
            return;
        };
        let (cx0, cy0) = (c.x(), c.y());
        let (cx1, cy1) = (cx0 + c.width(), cy0 + c.height());
        let overlap = |a0: f32, a1: f32, b0: f32, b1: f32| a1.min(b1) - a0.max(b0) > 1.0;
        let mut best: Option<(f32, Rc<Pane>)> = None;
        for p in self.panes.borrow().iter() {
            if Rc::ptr_eq(p, &cur) {
                continue;
            }
            let Some(o) = p.root.compute_bounds(&self.body) else {
                continue;
            };
            let (ox0, oy0) = (o.x(), o.y());
            let (ox1, oy1) = (ox0 + o.width(), oy0 + o.height());
            let dist = match dir {
                Dir::Left if ox1 <= cx0 + 1.0 && overlap(cy0, cy1, oy0, oy1) => cx0 - ox1,
                Dir::Right if ox0 >= cx1 - 1.0 && overlap(cy0, cy1, oy0, oy1) => ox0 - cx1,
                Dir::Up if oy1 <= cy0 + 1.0 && overlap(cx0, cx1, ox0, ox1) => cy0 - oy1,
                Dir::Down if oy0 >= cy1 - 1.0 && overlap(cx0, cx1, ox0, ox1) => oy0 - cy1,
                _ => continue,
            };
            if best.as_ref().is_none_or(|(d, _)| dist < *d) {
                best = Some((dist, p.clone()));
            }
        }
        if let Some((_, p)) = best {
            p.term.grab_focus();
        }
    }

    pub fn grab_focus(&self) {
        if let Some(p) = self.focused_pane() {
            p.term.grab_focus();
        }
    }

    pub fn open_search(&self) {
        self.search.open();
    }
}
