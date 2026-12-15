use std::sync::Arc;
use std::time::Instant;

use async_trait::async_trait;
use pikko_agent::computer::pap::{PapConfig, PapRead, PapUpdate};
use pikko_agent::computer::{
    BarState, Capture, ComputerAction, Element, HelperError, HelperEvent, InputHelper, Point, Rect,
};

use super::a11y_switch::{A11ySwitch, ZbusA11yStatus};
use super::activity::{Activity, PauseLatch};
use super::atspi::{AtspiRead, AtspiTree, NodeRef, ZbusAtspi};
use super::breakflag::BreakFlag;
use super::capture::WindowSource;
use super::config::PikkoConfig;
use super::elements::{self, NoShellGuard, Seen, ShellGuard};
use super::input::{Pad, WlInput};
use super::keymap::{CANT_TYPE, TypeStep, key_plan, type_plan};
use super::layout::RgbaFrame;
use super::perform::{self, Act};
use super::toplevels::LiveSource;
use super::windows::proc_scope_app_id;
use super::wl::WlHandle;
use super::xkb::XkbLookup;
use crate::pap::desktop::{Desktop, View};
use crate::pap::interim::{self, SharedSources};
use crate::pap::serve::serve;

/// Says how many windows and shell surfaces have their app's own tree
/// (counts only); `Desktop::build` reads those from it (Task 16).
fn log_native(native: &SharedSources, view: &View) {
    let sources = native.lock().unwrap_or_else(|e| e.into_inner());
    if sources.is_empty() {
        return;
    }
    let windows = interim::window_sources(&sources, view.windows).len();
    let shell = interim::shell_sources(&sources).len();
    eprintln!(
        "pap read: {windows} window(s) and {shell} shell surface(s) have their app's own tree"
    );
}

/// The virtual devices and the layout they type with, made on first use.
struct Input {
    pad: Pad<WlInput>,
    lookup: XkbLookup,
}

pub struct PikkoHelper {
    pub(super) config: PikkoConfig,
    /// Tripped by the pause latch (Task 22): a running `Type` or drag stops.
    break_flag: BreakFlag,
    input: Arc<std::sync::Mutex<Option<Input>>>,
    /// The shell's guard (R5): the D-Bus client in a real run (`with_guard`),
    /// and when none was given every read is refused; `--fake-guard` stands
    /// one in.
    guard: Arc<dyn ShellGuard>,
    /// Set for one `--even-while-sharing` session: `guard` then leaves a
    /// shared screen out of its answer.
    allow_shared: Arc<std::sync::atomic::AtomicBool>,
    /// What a real key or the mouse does while a session is on (R6).
    latch: Arc<PauseLatch>,
    /// The hardware-input watcher, started on first use.
    activity: std::sync::Mutex<Option<Activity>>,
    /// The AT-SPI reader, connected on first use.
    atspi: Arc<std::sync::Mutex<Option<AtspiTree<ZbusAtspi>>>>,
    /// The PAP desktop tree's ids and the trees sent lately (Task 4).
    desktop: Arc<std::sync::Mutex<Desktop>>,
    /// agentd's `[pap]` values, from its last `PapConfig`.
    #[allow(dead_code)] // read by the settle and invoke stages (Tasks 17, 29)
    pap_config: std::sync::Mutex<PapConfig>,
    /// Trees from Plutos's own apps and shell on the stage 2 socket
    /// (`pap::interim`; empty while it is off).
    native: SharedSources,
    /// Wait between choosing the output and requesting the copy.
    #[cfg(feature = "test-hooks")]
    pub(super) delay_before_copy: Option<std::time::Duration>,
    /// The connection thread to the trusted display, started on first use.
    pub(super) wl: tokio::sync::Mutex<Option<Arc<WlHandle>>>,
    /// The latest screen picture, in memory only and overwritten by the next.
    #[allow(dead_code)] // read by the look pipeline (Tasks 20 and 23)
    pub(super) latest: tokio::sync::Mutex<Option<RgbaFrame>>,
    /// The live window list `capture` and `elements` follow.
    pub(super) windows: Arc<dyn WindowSource>,
}

impl PikkoHelper {
    pub fn new(config: PikkoConfig) -> Self {
        let windows: Arc<dyn WindowSource> = Arc::new(LiveSource::new(config.display.clone()));
        let break_flag = BreakFlag::new();
        let allow_shared = Arc::new(std::sync::atomic::AtomicBool::new(false));
        Self {
            guard: Arc::new(elements::SharedOk::new(
                Arc::new(NoShellGuard),
                allow_shared.clone(),
            )),
            allow_shared,
            config,
            wl: tokio::sync::Mutex::new(None),
            latest: tokio::sync::Mutex::new(None),
            windows,
            latch: Arc::new(PauseLatch::new(break_flag.clone())),
            activity: std::sync::Mutex::new(None),
            break_flag,
            input: Arc::new(std::sync::Mutex::new(None)),
            atspi: Arc::new(std::sync::Mutex::new(None)),
            desktop: Arc::new(std::sync::Mutex::new(Desktop::new())),
            pap_config: std::sync::Mutex::new(PapConfig::default()),
            native: SharedSources::default(),
            #[cfg(feature = "test-hooks")]
            delay_before_copy: std::env::var("PIKKO_HELPER_DELAY_BEFORE_COPY_MS")
                .ok()
                .and_then(|v| v.parse().ok())
                .map(std::time::Duration::from_millis),
        }
    }

    #[cfg(feature = "test-hooks")]
    pub fn with_fake_guard(mut self, file: std::path::PathBuf) -> Self {
        self.guard = Arc::new(elements::SharedOk::new(
            Arc::new(elements::FileGuard(file)),
            self.allow_shared.clone(),
        ));
        self
    }

    /// Uses `guard` to reach the shell.
    pub fn with_guard(mut self, guard: Arc<dyn ShellGuard>) -> Self {
        self.guard = Arc::new(elements::SharedOk::new(guard, self.allow_shared.clone()));
        self
    }

    /// Reads the windows and the accessibility tree once, on a blocking
    /// thread. The accessibility switch is on for the length of the read and
    /// put back after (R16).
    async fn read_seen(&self, screens: Vec<Rect>, want_focus: bool) -> Result<Seen, HelperError> {
        let windows = self.windows.clone();
        let atspi = self.atspi.clone();
        let never_show = self.config.never_show.clone();
        tokio::task::spawn_blocking(move || {
            let list = windows
                .windows()
                .map_err(|_| HelperError::Failed("I can't list the windows right now.".into()))?;
            let status = ZbusA11yStatus::connect();
            let _switch = status.as_ref().ok().map(|s| A11ySwitch::on(s));
            let mut slot = atspi.lock().unwrap_or_else(|e| e.into_inner());
            if slot.is_none() {
                // A bus that can't be reached reads nothing: every window is hidden whole.
                *slot = ZbusAtspi::connect()
                    .ok()
                    .map(|r| AtspiTree::new(r, Vec::new()));
            }
            Ok(elements::collect(
                slot.as_mut(),
                &list,
                &never_show,
                &screens,
                &proc_scope_app_id,
                want_focus,
            ))
        })
        .await
        .map_err(|_| HelperError::Failed("I couldn't read the screen.".into()))?
    }

    /// Reads the desktop for PAP after the guard answered `state`: runs `f`
    /// on the desktop, the AT-SPI reader and what the read sees, on a
    /// blocking thread, with the accessibility switch on for the length of
    /// the read (R16).
    async fn on_desktop<T: Send + 'static>(
        &self,
        state: &elements::GuardState,
        screens: Vec<Rect>,
        f: impl FnOnce(&mut Desktop, Option<&mut AtspiTree<ZbusAtspi>>, &View) -> T + Send + 'static,
    ) -> Result<T, HelperError> {
        let (windows, atspi, desktop, native) = (
            self.windows.clone(),
            self.atspi.clone(),
            self.desktop.clone(),
            self.native.clone(),
        );
        let never_show = self.config.never_show.clone();
        let system_prompt = state.system_prompt;
        let protected: Vec<Rect> = state.protected.iter().map(|p| p.rect).collect();
        tokio::task::spawn_blocking(move || {
            let list = windows
                .windows()
                .map_err(|_| HelperError::Failed("I can't list the windows right now.".into()))?;
            let status = ZbusA11yStatus::connect();
            let _switch = status.as_ref().ok().map(|s| A11ySwitch::on(s));
            let mut slot = atspi.lock().unwrap_or_else(|e| e.into_inner());
            if slot.is_none() {
                // A bus that can't be reached reads nothing: every window is hidden whole.
                *slot = ZbusAtspi::connect()
                    .ok()
                    .map(|r| AtspiTree::new(r, Vec::new()));
            }
            let mut desktop = desktop.lock().unwrap_or_else(|e| e.into_inner());
            let view = View {
                windows: &list,
                screens: &screens,
                never_show: &never_show,
                scope_of: &proc_scope_app_id,
                system_prompt,
                protected: &protected,
                native: Some(&native),
            };
            Ok(f(&mut desktop, slot.as_mut(), &view))
        })
        .await
        .map_err(|_| HelperError::Failed("I couldn't read the screen.".into()))?
    }

    /// Opens the virtual devices if needed and does one action whose points
    /// are already found (`perform`, Task 30, has run every check).
    async fn run_act(&self, action: Act, screens: Vec<Rect>) -> Result<(), HelperError> {
        let (input, display, breaks) = (
            self.input.clone(),
            self.config.display.clone(),
            self.break_flag.clone(),
        );
        let (atspi, windows) = (self.atspi.clone(), self.windows.clone());
        tokio::task::spawn_blocking(move || {
            let mut slot = input.lock().unwrap_or_else(|e| e.into_inner());
            if slot.is_none() {
                *slot = Some(Input::connect(&display, breaks)?);
            }
            let Some(inp) = slot.as_mut() else {
                return Err(HelperError::Unreachable);
            };
            let result = inp.run(&action, &screens, &atspi, &*windows);
            if matches!(&result, Err(HelperError::Failed(w)) if w == super::input::LOST)
                || matches!(result, Err(HelperError::Unreachable))
            {
                *slot = None; // a broken connection is made again next time
            }
            result
        })
        .await
        .map_err(|_| HelperError::Failed("I couldn't do that.".into()))?
    }

    /// Starts the hardware-input watcher if it isn't running. Needs the
    /// runtime the shell calls run on. If the compositor has no such
    /// protocol the watcher stays absent and activity is unknown.
    fn ensure_activity(&self) {
        let mut slot = self.activity.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(Activity::alive) {
            return;
        }
        *slot = None;
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            *slot = Activity::start(
                &self.config.display,
                self.latch.clone(),
                self.guard.clone(),
                rt,
            );
        }
    }

    pub fn config(&self) -> &PikkoConfig {
        &self.config
    }

    /// Starts the stage 2 PAP socket if the config turns it on (inside the
    /// runtime). None when it is off or can't start (said on stderr).
    pub fn start_interim(&self) -> Option<interim::Listener> {
        match interim::listen(
            &self.config,
            self.native.clone(),
            Arc::new(interim::ProcPeers),
        ) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("pap interim: the socket didn't start: {e}");
                None
            }
        }
    }

    /// Whether the trusted display accepts a connection. Nothing is sent.
    pub fn display_reachable(&self) -> bool {
        std::os::unix::net::UnixStream::connect(&self.config.display).is_ok()
    }
}

#[async_trait]
impl InputHelper for PikkoHelper {
    async fn screens(&self) -> Result<Vec<Rect>, HelperError> {
        if !self.display_reachable() {
            return Err(HelperError::Unreachable);
        }
        self.screens_now().await
    }
    async fn capture(&self, window: Option<&str>) -> Result<Capture, HelperError> {
        if !self.display_reachable() {
            return Err(HelperError::Unreachable);
        }
        self.capture_now(window).await
    }
    async fn elements(&self) -> Result<Vec<Element>, HelperError> {
        if !self.display_reachable() {
            return Err(HelperError::Unreachable);
        }
        // The shell is asked first (R5), before anything is read.
        let state = elements::check(&*self.guard).await?;
        let screens = self.screens_now().await?;
        elements::elements_after_guard(
            &state,
            &screens,
            &self.config.never_show,
            self.read_seen(screens.clone(), false),
        )
        .await
    }
    async fn element_at(&self, p: Point) -> Result<Option<Element>, HelperError> {
        if !self.display_reachable() {
            return Err(HelperError::Unreachable);
        }
        let state = elements::check(&*self.guard).await?;
        let screens = self.screens_now().await?;
        elements::element_at_after_guard(
            &state,
            &screens,
            p,
            self.read_seen(screens.clone(), false),
        )
        .await
    }
    async fn focused(&self) -> Result<Option<Element>, HelperError> {
        if !self.display_reachable() {
            return Err(HelperError::Unreachable);
        }
        let state = elements::check(&*self.guard).await?;
        let screens = self.screens_now().await?;
        elements::focused_after_guard(&state, &screens, self.read_seen(screens.clone(), true)).await
    }
    async fn perform(&self, a: &ComputerAction) -> Result<(), HelperError> {
        self.perform_seen(a, None).await
    }
    async fn perform_seen(
        &self,
        a: &ComputerAction,
        pap_seq: Option<u64>,
    ) -> Result<(), HelperError> {
        // The shell opens apps and needs no screen; everything else does.
        let on_screen = !matches!(
            a,
            ComputerAction::Look { .. }
                | ComputerAction::Done { .. }
                | ComputerAction::GiveUp { .. }
                | ComputerAction::AskUser { .. }
                | ComputerAction::OpenApp { .. }
        );
        if on_screen && !self.display_reachable() {
            return Err(HelperError::Unreachable);
        }
        perform::perform_seen(&*self.guard, &Live(self), a, pap_seq).await
    }
    async fn user_active_since(&self, t: Instant) -> Result<bool, HelperError> {
        self.ensure_activity();
        // Unknown counts as active: the safe answer is to pause.
        Ok(self.latch.since(t).unwrap_or(true))
    }
    async fn bar(&self, state: BarState) -> Result<(), HelperError> {
        // The watcher is on before any bar is up, and the latch knows the new
        // state before the shell does, so a key pressed while the call is in
        // flight is judged by the state the person is about to see.
        self.ensure_activity();
        self.latch.bar_sent(&state);
        self.guard.bar(state).await
    }
    async fn shared(&self) -> Result<bool, HelperError> {
        Ok(self.guard.guard().await?.shared)
    }
    async fn allow_shared(&self, allow: bool) -> Result<(), HelperError> {
        self.allow_shared
            .store(allow, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
    async fn pap_read(&self, req: PapRead) -> Result<PapUpdate, HelperError> {
        if !self.display_reachable() {
            return Err(HelperError::Unreachable);
        }
        // The shell is asked first (R5): a locked or shared screen is refused.
        let state = elements::check(&*self.guard).await?;
        let screens = self.screens_now().await?;
        let native = self.native.clone();
        self.on_desktop(&state, screens, move |desktop, tree, view| {
            log_native(&native, view);
            serve(desktop, tree, view, &req)
        })
        .await?
    }
    async fn pap_config(&self, c: PapConfig) -> Result<(), HelperError> {
        // Kept for the stages that use it (settle, invoke timeouts, canvas).
        *self.pap_config.lock().unwrap_or_else(|e| e.into_inner()) = c;
        Ok(())
    }
    async fn events(&self) -> Result<Vec<HelperEvent>, HelperError> {
        // The shell's own events (its buttons) and the latch's Pause, in order.
        let shell = self.guard.events().await;
        let own = self.latch.take_events();
        match shell {
            Ok(mut all) => {
                all.extend(own);
                Ok(all)
            }
            // The shell not answering must not lose a Pause the helper noticed itself.
            Err(_) if !own.is_empty() => Ok(own),
            Err(e) => Err(e),
        }
    }
}

/// The helper's live side, as `perform` sees it.
struct Live<'a>(&'a PikkoHelper);

#[async_trait]
impl perform::Surface for Live<'_> {
    fn never_show(&self) -> &pikko_agent::computer::NeverShow {
        &self.0.config.never_show
    }
    async fn begin(&self) {
        self.0.break_flag.reset();
    }
    async fn screens(&self) -> Result<Vec<Rect>, HelperError> {
        self.0.screens_now().await
    }
    async fn elements(
        &self,
        state: &elements::GuardState,
        screens: &[Rect],
    ) -> Result<Vec<Element>, HelperError> {
        elements::elements_after_guard(
            state,
            screens,
            &self.0.config.never_show,
            self.0.read_seen(screens.to_vec(), false),
        )
        .await
    }
    async fn run(&self, act: Act, screens: Vec<Rect>) -> Result<(), HelperError> {
        self.0.run_act(act, screens).await
    }
    async fn pap_ref(
        &self,
        state: &elements::GuardState,
        screens: &[Rect],
        r: &str,
        pap_seq: Option<u64>,
    ) -> Result<Option<Element>, HelperError> {
        // Read now, not the last tree sent: a window may have moved since.
        let r = r.to_string();
        self.0
            .on_desktop(state, screens.to_vec(), move |desktop, tree, view| {
                desktop.ref_now(tree, view, &r, pap_seq)
            })
            .await
    }
}

impl Input {
    fn connect(display: &std::path::Path, breaks: BreakFlag) -> Result<Self, HelperError> {
        let lookup = XkbLookup::from_env()?;
        let dev = WlInput::connect(display, lookup.keymap_text(), lookup.masks())?;
        #[allow(unused_mut)]
        let mut pad = Pad::new(dev, breaks);
        #[cfg(feature = "test-hooks")]
        {
            let ms = |k: &str| {
                std::env::var(k)
                    .ok()
                    .and_then(|v| v.parse::<u64>().ok())
                    .map(std::time::Duration::from_millis)
            };
            if let Some(d) = ms("PIKKO_HELPER_DRAG_STEP_MS") {
                pad.drag_step = d;
            }
            if let Some(d) = ms("PIKKO_HELPER_KEY_HOLD_MS") {
                pad.key_hold = d;
            }
        }
        Ok(Self { pad, lookup })
    }

    fn run(
        &mut self,
        a: &Act,
        screens: &[Rect],
        atspi: &Arc<std::sync::Mutex<Option<AtspiTree<ZbusAtspi>>>>,
        windows: &dyn WindowSource,
    ) -> Result<(), HelperError> {
        match a {
            Act::Click(p, b, n) => self.pad.click(*p, *b, *n, screens),
            Act::Drag(from, to) => self.pad.drag(*from, *to, screens),
            Act::Scroll(at, dir, amount) => self.pad.scroll(*at, *dir, *amount, screens),
            Act::Press(combo) => {
                let plan = key_plan(combo, &self.lookup)?;
                self.pad.keys(&plan)
            }
            Act::Type(text) => {
                let steps = type_plan(text, &self.lookup);
                // Text the keys can't make goes in through AT-SPI. If there is
                // nowhere to put it, nothing at all is typed.
                if steps.iter().any(|s| matches!(s, TypeStep::Insert(_))) {
                    focused_editable(atspi, windows)
                        .map_err(|_| HelperError::Failed(CANT_TYPE.into()))?;
                }
                self.pad
                    .type_steps(&steps, &mut |t| insert_into_focused(atspi, windows, t))
            }
        }
    }
}

/// The focused node of the focused window's app, if it takes text.
fn focused_editable(
    atspi: &std::sync::Mutex<Option<AtspiTree<ZbusAtspi>>>,
    windows: &dyn WindowSource,
) -> Result<NodeRef, String> {
    let list = windows.windows()?;
    let win = list
        .iter()
        .filter(|w| w.focused() && !w.minimised())
        .min_by_key(|w| w.stacking)
        .cloned()
        .ok_or("no window has focus")?;
    let status = ZbusA11yStatus::connect();
    let _switch = status.as_ref().ok().map(|s| A11ySwitch::on(s));
    let mut slot = atspi.lock().unwrap_or_else(|e| e.into_inner());
    if slot.is_none() {
        *slot = ZbusAtspi::connect()
            .ok()
            .map(|r| AtspiTree::new(r, Vec::new()));
    }
    let tree = slot
        .as_mut()
        .ok_or("the accessibility bus is not reachable")?;
    tree.begin_read(list);
    let apps = tree.apps().ok_or("the accessibility bus did not answer")?;
    let app = apps
        .iter()
        .find(|a| a.pid == Some(win.pid))
        .ok_or("the focused app is not on the bus")?;
    let node = tree
        .focused_node(std::slice::from_ref(&app.root), elements::FOCUS_CAP)
        .ok_or("nothing in the window has keyboard focus")?;
    let raw = tree
        .reader_mut()
        .raw(&node)
        .ok_or("the focused object did not answer")?;
    if raw.states.iter().any(|s| s == "editable") {
        Ok(node)
    } else {
        Err("the focused object takes no text".into())
    }
}

fn insert_into_focused(
    atspi: &std::sync::Mutex<Option<AtspiTree<ZbusAtspi>>>,
    windows: &dyn WindowSource,
    text: &str,
) -> Result<(), String> {
    let node = focused_editable(atspi, windows)?;
    let status = ZbusA11yStatus::connect();
    let _switch = status.as_ref().ok().map(|s| A11ySwitch::on(s));
    let mut slot = atspi.lock().unwrap_or_else(|e| e.into_inner());
    let tree = slot
        .as_mut()
        .ok_or("the accessibility bus is not reachable")?;
    tree.reader_mut().insert_text(&node, text)
}
