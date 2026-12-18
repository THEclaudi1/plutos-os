//! `AtspiTree`: an `AtspiRead` plus the compositor's windows, as the
//! `walk::Tree` the shared walker reads.
//!
//! GTK 4 on Wayland gives no screen coordinates: extents are relative to the
//! window. A node's screen frame is therefore the origin of the compositor
//! window it is drawn in plus its relative extents, and only when the AT-SPI
//! window and the compositor window agree in size (R15). Otherwise the node
//! has no frame, which `walk.rs` takes to mean the window is hidden whole.
//!
//! A web page in a window is another process on the bus, hung under the
//! widget that shows it, and WebKit gives the places of its parts from that
//! widget's corner. In a window with something above the page (a top of its
//! own, a browser's bar) that isn't the window's corner. What is scrolled out
//! of the page is cut off there: a click on it would land on what is above.

use std::collections::{HashMap, HashSet};

use pikko_agent::computer::{Point, Rect};

use super::{AtspiApp, AtspiRead, NodeRef, Raw};
use crate::logic::{NameParts, element_name};
use crate::pikko::atspi_roles::{is_secure_role, translate_role_with_states};
use crate::pikko::frames::{screen_frame, window_origin_ok};
use crate::pikko::windows::CompWindow;
use crate::walk::{DefaultButton, NodeInfo, Tree};

/// Most nodes looked at when searching a window for its default button.
const DEFAULT_SEARCH_CAP: usize = 5000;

/// What a node's extents count from on the screen.
#[derive(Debug, Clone, Copy, Default)]
struct Place {
    /// The corner of its window, or of its page. `None` when the window did
    /// not check out.
    origin: Option<Point>,
    /// The page it is in, when that is a process of its own.
    page: Option<Rect>,
}

pub struct AtspiTree<R: AtspiRead> {
    reader: R,
    windows: Vec<CompWindow>,
    /// App bus name to process id, from `apps`.
    pids: HashMap<String, i32>,
    /// Apps that missed a call in this read: not asked again until the next.
    dead: HashSet<String>,
    /// This read's answers, so nothing is asked twice.
    raws: HashMap<NodeRef, Option<Raw>>,
    places: HashMap<NodeRef, Place>,
    /// This read asks for detail (the PAP bridge), and so follows children
    /// on their parent's own bus only (`followed`).
    detail: bool,
}

impl<R: AtspiRead> AtspiTree<R> {
    pub fn new(reader: R, windows: Vec<CompWindow>) -> Self {
        Self {
            reader,
            windows,
            pids: HashMap::new(),
            dead: HashSet::new(),
            raws: HashMap::new(),
            places: HashMap::new(),
            detail: false,
        }
    }

    /// Starts a read: forgets what the last one saw and lets every app be
    /// asked again. The read is plain until `set_detail` asks for more.
    pub fn begin_read(&mut self, windows: Vec<CompWindow>) {
        self.windows = windows;
        self.dead.clear();
        self.raws.clear();
        self.places.clear();
        self.reader.begin_read();
        self.set_detail(false);
    }

    /// Makes this read also ask for the detail fields of `Raw` (the PAP
    /// bridge). Call it right after `begin_read`, before anything is read.
    /// A detailed read follows children on their parent's bus only.
    pub fn set_detail(&mut self, on: bool) {
        self.detail = on;
        self.reader.set_detail(on);
    }

    /// The children of `parent` this read follows. An app names its own
    /// children, and may name an object on another app's bus (an embedded
    /// plug, or a hostile reference into a never-show app). A detailed read
    /// never follows those: nothing at all is asked of the other app, and
    /// the bridge marks the parent as cut. A plain read follows all, as
    /// before.
    fn followed(&self, parent: &NodeRef, kids: Vec<NodeRef>) -> Vec<NodeRef> {
        if self.detail {
            kids.into_iter().filter(|k| k.bus == parent.bus).collect()
        } else {
            kids
        }
    }

    /// What this read already got for `n`, without asking the bus: None if
    /// it wasn't asked for or didn't answer.
    pub fn cached(&self, n: &NodeRef) -> Option<&Raw> {
        self.raws.get(n).and_then(Option::as_ref)
    }

    /// The apps on the bus; remembers which process each one is.
    pub fn apps(&mut self) -> Option<Vec<AtspiApp>> {
        let apps = self.reader.app_roots()?;
        for a in &apps {
            if let Some(pid) = a.pid {
                self.pids.insert(a.root.bus.clone(), pid);
            }
        }
        Some(apps)
    }

    pub fn reader_mut(&mut self) -> &mut R {
        &mut self.reader
    }

    /// The tree path of the first node under `roots` that has keyboard focus,
    /// numbered as `read_app` numbers it (the root's index among `roots`, then
    /// child indexes), looking at no more than `cap` nodes.
    pub fn focused_path(&mut self, roots: &[NodeRef], cap: usize) -> Option<Vec<usize>> {
        self.find_focused(roots, cap).map(|(path, _)| path)
    }

    /// The first node under `roots` that has keyboard focus, as the bus names it.
    pub fn focused_node(&mut self, roots: &[NodeRef], cap: usize) -> Option<NodeRef> {
        self.find_focused(roots, cap).map(|(_, node)| node)
    }

    fn find_focused(&mut self, roots: &[NodeRef], cap: usize) -> Option<(Vec<usize>, NodeRef)> {
        let mut stack: Vec<(NodeRef, Vec<usize>)> = roots
            .iter()
            .enumerate()
            .rev()
            .map(|(i, r)| (r.clone(), vec![i]))
            .collect();
        let mut looked_at = 0usize;
        while let Some((n, path)) = stack.pop() {
            looked_at += 1;
            if looked_at > cap {
                return None;
            }
            let Some(raw) = self.fetch(&n) else { continue };
            if raw.states.iter().any(|s| s == "focused") {
                return Some((path, n));
            }
            for (i, k) in self.followed(&n, raw.children).iter().enumerate().rev() {
                let mut p = path.clone();
                p.push(i);
                stack.push((k.clone(), p));
            }
        }
        None
    }

    fn fetch(&mut self, n: &NodeRef) -> Option<Raw> {
        if let Some(known) = self.raws.get(n) {
            return known.clone();
        }
        if self.dead.contains(&n.bus) {
            return None;
        }
        let r = self.reader.raw(n);
        if r.is_none() {
            self.dead.insert(n.bus.clone());
        }
        self.raws.insert(n.clone(), r.clone());
        r
    }

    /// The compositor window an AT-SPI window is, if it is exactly one and the
    /// sizes agree: its screen origin.
    fn window_place(&self, n: &NodeRef, raw: &Raw, is_sheet: bool) -> Option<Place> {
        let inherited = self.places.get(n).copied();
        let rel = raw.rel_extents?;
        let pid = self.pids.get(&n.bus).copied();
        let ours: Vec<&CompWindow> = self
            .windows
            .iter()
            .filter(|w| pid.is_none_or(|p| w.pid == p))
            .collect();
        let titled: Vec<&CompWindow> = ours
            .iter()
            .copied()
            .filter(|w| w.title == raw.name)
            .collect();
        // A dialog the compositor knows nothing of is drawn inside its parent.
        if is_sheet && titled.is_empty() {
            return inherited;
        }
        let pool = if titled.is_empty() { ours } else { titled };
        let fits: Vec<&CompWindow> = pool
            .into_iter()
            .filter(|w| window_origin_ok(w.rect, (rel.width, rel.height)))
            .collect();
        let first = fits.first()?;
        // Two different windows that both fit: can't tell which, so none.
        if fits.iter().any(|w| w.rect != first.rect) {
            return None;
        }
        Some(Place {
            origin: Some(Point {
                x: first.rect.x,
                y: first.rect.y,
            }),
            page: None,
        })
    }
}

/// What of `f` is inside `page`: no area when it is scrolled out whole.
fn cut(f: Rect, page: Rect) -> Rect {
    let (x, y) = (f.x.max(page.x), f.y.max(page.y));
    let (right, bottom) = (
        (f.x + f.width).min(page.x + page.width),
        (f.y + f.height).min(page.y + page.height),
    );
    Rect {
        x,
        y,
        width: (right - x).max(0.0),
        height: (bottom - y).max(0.0),
    }
}

fn is_window(ax_role: &str) -> bool {
    ax_role == "AXWindow" || ax_role == "AXSheet"
}

impl<R: AtspiRead> Tree for AtspiTree<R> {
    type Node = NodeRef;

    fn read(&mut self, n: &NodeRef) -> Option<(NodeInfo, Vec<NodeRef>)> {
        let raw = self.fetch(n)?;
        let multi_line = raw.states.iter().any(|s| s == "multi line");
        let role = translate_role_with_states(&raw.role, multi_line);
        let secure = is_secure_role(&raw.role);
        let place = if is_window(role) {
            self.window_place(n, &raw, role == "AXSheet")
        } else {
            self.places.get(n).copied()
        }
        .unwrap_or_default();
        let frame = place
            .origin
            .zip(raw.rel_extents)
            .and_then(|(o, rel)| screen_frame(o, rel));
        let page = frame
            .filter(|f| f.width > 0.0 && f.height > 0.0)
            .map(|f| Place {
                origin: Some(Point { x: f.x, y: f.y }),
                page: Some(f),
            });
        for k in &raw.children {
            let own = if k.bus == n.bus { None } else { page };
            self.places.insert(k.clone(), own.unwrap_or(place));
        }
        // A password box is covered whole, wherever it is.
        let frame = match (frame, place.page) {
            (Some(f), Some(page)) if !secure => Some(cut(f, page)),
            _ => frame,
        };
        let name = element_name(&NameParts {
            role,
            title: &raw.name,
            secure,
            ..Default::default()
        });
        let enabled = raw
            .states
            .iter()
            .any(|s| s == "enabled" || s == "sensitive");
        let info = NodeInfo {
            role: role.into(),
            title: name.clone(),
            name,
            secure,
            frame,
            enabled,
        };
        Some((info, self.followed(n, raw.children)))
    }

    fn default_button(&mut self, window: &NodeRef) -> DefaultButton<NodeRef> {
        let mut stack = vec![window.clone()];
        let mut looked_at = 0usize;
        let mut unknown = false;
        while let Some(n) = stack.pop() {
            looked_at += 1;
            if looked_at > DEFAULT_SEARCH_CAP {
                unknown = true;
                break;
            }
            let Some(raw) = self.fetch(&n) else {
                unknown = true;
                continue;
            };
            let multi_line = raw.states.iter().any(|s| s == "multi line");
            let role = translate_role_with_states(&raw.role, multi_line);
            if n != *window {
                if raw.is_default || raw.states.iter().any(|s| s == "default") {
                    return DefaultButton::Known(Some(n));
                }
                // A dialog under the window has its own default button.
                if is_window(role) {
                    continue;
                }
            }
            let kids = self.followed(&n, raw.children);
            stack.extend(kids.into_iter().rev());
        }
        if unknown {
            DefaultButton::Unknown
        } else {
            DefaultButton::Known(None)
        }
    }

    fn window_number(&mut self, _n: &NodeRef) -> Option<u32> {
        None
    }
}
