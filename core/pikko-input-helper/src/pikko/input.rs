//! Virtual pointer and keyboard on the Pikko desktop (Task 29).
//!
//! `Pad` is the pure part: it decides what goes to a device and in what
//! order, remembers what is held, and lets everything go on stop, on any
//! error and when the `BreakFlag` trips. The device itself is a `RawDevice`:
//! the Wayland one (Linux) is below, a recording fake is in the tests.
//! A killed helper cannot release anything; that case is the compositor's
//! (guarantee G of Task 8a).

use std::time::Duration;

use pikko_agent::computer::{Button, Dir, HelperError, Point, Rect};

use super::breakflag::BreakFlag;
use super::keymap::{CANT_TYPE, KeyEvent, KeyPlan, TypeStep};
use crate::logic::{STOPPED, drag_path, on_a_screen, post_until_stopped, scroll_lines};

pub const OFF_SCREEN: &str = "That spot isn't on any screen.";
pub const LOST: &str = "I lost the connection to the screen.";

/// Linux button codes (`linux/input-event-codes.h`).
pub const BTN_LEFT: u32 = 272;
pub const BTN_RIGHT: u32 = 273;

/// Points a drag passes through after the press.
pub const DRAG_STEPS: usize = 12;

/// What a virtual input device can be told to do.
pub trait RawDevice {
    /// A move to `x`,`y` inside an `w` by `h` box that is the whole layout.
    fn motion_abs(&mut self, x: u32, y: u32, w: u32, h: u32) -> Result<(), HelperError>;
    fn button(&mut self, code: u32, down: bool) -> Result<(), HelperError>;
    /// Wheel lines: positive is up / left (`scroll_lines`).
    fn scroll(&mut self, vertical: i32, horizontal: i32) -> Result<(), HelperError>;
    fn key(&mut self, code: u32, down: bool) -> Result<(), HelperError>;
    /// Returns once the compositor has everything sent so far.
    fn sync(&mut self) -> Result<(), HelperError>;
}

/// The smallest box holding every screen: (x, y, width, height).
pub fn layout_box(screens: &[Rect]) -> Option<(f64, f64, f64, f64)> {
    let first = screens.first()?;
    let (mut x0, mut y0, mut x1, mut y1) = (
        first.x,
        first.y,
        first.x + first.width,
        first.y + first.height,
    );
    for s in &screens[1..] {
        x0 = x0.min(s.x);
        y0 = y0.min(s.y);
        x1 = x1.max(s.x + s.width);
        y1 = y1.max(s.y + s.height);
    }
    Some((x0, y0, x1 - x0, y1 - y0))
}

pub struct Pad<D: RawDevice> {
    dev: D,
    breaks: BreakFlag,
    buttons: Vec<u32>,
    keys: Vec<u32>,
    /// Wait between the points of a drag.
    pub drag_step: Duration,
    /// Wait after each key goes down (a test seam; zero in a shipped build).
    pub key_hold: Duration,
    /// Wait after the pointer arrives on a spot, before a button or the wheel
    /// acts there: the compositor and the app need a moment to see it is there.
    pub settle: Duration,
}

impl<D: RawDevice> Pad<D> {
    pub fn new(dev: D, breaks: BreakFlag) -> Self {
        Self {
            dev,
            breaks,
            buttons: Vec::new(),
            keys: Vec::new(),
            drag_step: Duration::from_millis(15),
            key_hold: Duration::ZERO,
            settle: Duration::from_millis(60),
        }
    }

    pub fn device(&self) -> &D {
        &self.dev
    }

    /// What is held right now: (buttons, keys).
    pub fn held(&self) -> (usize, usize) {
        (self.buttons.len(), self.keys.len())
    }

    /// Lets go of everything held, newest first, whatever goes wrong on the way.
    pub fn release_all(&mut self) {
        while let Some(b) = self.buttons.pop() {
            let _ = self.dev.button(b, false);
        }
        while let Some(k) = self.keys.pop() {
            let _ = self.dev.key(k, false);
        }
        let _ = self.dev.sync();
    }

    /// Runs `f`; on an error, or when the flag has tripped, everything is let go.
    fn guarded<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T, HelperError>,
    ) -> Result<T, HelperError> {
        let out = f(self);
        let out = match out {
            Ok(_) if self.breaks.is_tripped() => Err(HelperError::Failed(STOPPED.into())),
            other => other,
        };
        if out.is_err() {
            self.release_all();
        } else if self.dev.sync().is_err() {
            self.release_all();
            return Err(HelperError::Failed(LOST.into()));
        }
        out
    }

    fn move_to(&mut self, p: Point, screens: &[Rect]) -> Result<(), HelperError> {
        // Outside every screen is refused, never moved onto one.
        if !on_a_screen(p, screens) {
            return Err(HelperError::Failed(OFF_SCREEN.into()));
        }
        let (bx, by, bw, bh) =
            layout_box(screens).ok_or_else(|| HelperError::Failed(OFF_SCREEN.into()))?;
        let x = (p.x - bx).round().clamp(0.0, bw - 1.0) as u32;
        let y = (p.y - by).round().clamp(0.0, bh - 1.0) as u32;
        self.dev.motion_abs(x, y, bw as u32, bh as u32)
    }

    /// Moves to `p` and waits until the pointer has been seen there.
    fn arrive(&mut self, p: Point, screens: &[Rect]) -> Result<(), HelperError> {
        self.move_to(p, screens)?;
        self.dev.sync()?;
        if !self.settle.is_zero() {
            std::thread::sleep(self.settle);
        }
        Ok(())
    }

    fn press(&mut self, code: u32) -> Result<(), HelperError> {
        self.buttons.push(code);
        self.dev.button(code, true)
    }

    fn release(&mut self, code: u32) -> Result<(), HelperError> {
        self.buttons.retain(|b| *b != code);
        self.dev.button(code, false)
    }

    /// Absolute within the logical layout; a point outside every screen is refused.
    pub fn pointer_move_abs(&mut self, p: Point, screens: &[Rect]) -> Result<(), HelperError> {
        self.guarded(|s| s.move_to(p, screens))
    }

    pub fn click(
        &mut self,
        p: Point,
        button: Button,
        count: u8,
        screens: &[Rect],
    ) -> Result<(), HelperError> {
        let code = match button {
            Button::Left => BTN_LEFT,
            Button::Right => BTN_RIGHT,
        };
        self.guarded(|s| {
            s.arrive(p, screens)?;
            for _ in 0..count.max(1) {
                s.press(code)?;
                s.release(code)?;
            }
            Ok(())
        })
    }

    /// Press at `from`, walk to `to` in steps, release.
    pub fn drag(&mut self, from: Point, to: Point, screens: &[Rect]) -> Result<(), HelperError> {
        // Both ends are checked before anything moves.
        if !on_a_screen(from, screens) || !on_a_screen(to, screens) {
            return Err(HelperError::Failed(OFF_SCREEN.into()));
        }
        let path = drag_path(from, to, DRAG_STEPS);
        self.guarded(|s| {
            s.arrive(from, screens)?;
            s.press(BTN_LEFT)?;
            s.dev.sync()?;
            let mut failed: Option<HelperError> = None;
            let breaks = s.breaks.clone();
            let pause = s.drag_step;
            let result = post_until_stopped(&path, &|| breaks.is_tripped(), &mut |p| {
                if failed.is_some() {
                    return;
                }
                std::thread::sleep(pause);
                if let Err(e) = s.move_to(*p, screens).and_then(|()| s.dev.sync()) {
                    failed = Some(e);
                }
            });
            if let Some(e) = failed {
                return Err(e);
            }
            result?;
            s.release(BTN_LEFT)
        })
    }

    pub fn scroll(
        &mut self,
        at: Option<Point>,
        dir: Dir,
        amount: u8,
        screens: &[Rect],
    ) -> Result<(), HelperError> {
        let (v, h) = scroll_lines(dir, amount);
        self.guarded(|s| {
            if let Some(p) = at {
                s.arrive(p, screens)?;
            }
            s.dev.scroll(v, h)
        })
    }

    fn run_events(&mut self, plan: &KeyPlan) -> Result<(), HelperError> {
        for e in &plan.0 {
            match *e {
                KeyEvent::Down(k) => {
                    self.keys.push(k);
                    self.dev.key(k, true)?;
                    if !self.key_hold.is_zero() {
                        self.dev.sync()?;
                        std::thread::sleep(self.key_hold);
                    }
                }
                KeyEvent::Up(k) => {
                    self.keys.retain(|h| *h != k);
                    self.dev.key(k, false)?;
                }
            }
        }
        Ok(())
    }

    pub fn keys(&mut self, plan: &KeyPlan) -> Result<(), HelperError> {
        self.guarded(|s| s.run_events(plan))
    }

    /// Types the steps in order. `insert` puts text in through AT-SPI. The
    /// flag is looked at before every step, so a long text stops within one
    /// chunk. Anything short of all of it is an error.
    pub fn type_steps(
        &mut self,
        steps: &[TypeStep],
        insert: &mut dyn FnMut(&str) -> Result<(), String>,
    ) -> Result<(), HelperError> {
        self.guarded(|s| {
            let failed: std::cell::RefCell<Option<HelperError>> = std::cell::RefCell::new(None);
            let breaks = s.breaks.clone();
            let result = post_until_stopped(
                steps,
                &|| breaks.is_tripped() || failed.borrow().is_some(),
                &mut |step| {
                    let r = match step {
                        TypeStep::Keys(plan) => s.run_events(plan).and_then(|()| s.dev.sync()),
                        TypeStep::Insert(text) => {
                            insert(text).map_err(|_| HelperError::Failed(CANT_TYPE.into()))
                        }
                    };
                    if let Err(e) = r {
                        *failed.borrow_mut() = Some(e);
                    }
                },
            );
            match failed.into_inner() {
                Some(e) => Err(e),
                None => result,
            }
        })
    }
}

impl<D: RawDevice> Drop for Pad<D> {
    /// A clean exit lets go of everything too.
    fn drop(&mut self) {
        self.release_all();
    }
}

#[cfg(target_os = "linux")]
pub use wayland::WlInput;

/// The virtual pointer and keyboard on the trusted Wayland socket (Linux).
#[cfg(target_os = "linux")]
mod wayland {
    use std::fs::File;
    use std::io::Write;
    use std::os::fd::{AsFd, FromRawFd};
    use std::path::Path;
    use std::time::Instant;

    use pikko_agent::computer::HelperError;
    use wayland_client::globals::{GlobalListContents, registry_queue_init};
    use wayland_client::protocol::wl_pointer::{Axis, AxisSource, ButtonState};
    use wayland_client::protocol::wl_registry::WlRegistry;
    use wayland_client::protocol::wl_seat::WlSeat;
    use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle};
    use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_manager_v1::{self, ZwpVirtualKeyboardManagerV1};
    use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_v1::{self, ZwpVirtualKeyboardV1};
    use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_manager_v1::{self, ZwlrVirtualPointerManagerV1};
    use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_v1::{self, ZwlrVirtualPointerV1};

    use super::{LOST, RawDevice};
    use crate::pikko::keymap::{KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_RIGHTALT};
    use crate::pikko::xkb::ModMasks;

    struct Dummy;

    macro_rules! ignore_events {
        ($($iface:ty, $ev:ty);* $(;)?) => {$(
            impl Dispatch<$iface, ()> for Dummy {
                fn event(_: &mut Self, _: &$iface, _: $ev, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
            }
        )*};
    }
    ignore_events! {
        WlSeat, wayland_client::protocol::wl_seat::Event;
        ZwlrVirtualPointerManagerV1, zwlr_virtual_pointer_manager_v1::Event;
        ZwlrVirtualPointerV1, zwlr_virtual_pointer_v1::Event;
        ZwpVirtualKeyboardManagerV1, zwp_virtual_keyboard_manager_v1::Event;
        ZwpVirtualKeyboardV1, zwp_virtual_keyboard_v1::Event;
    }

    impl Dispatch<WlRegistry, GlobalListContents> for Dummy {
        fn event(
            _: &mut Self,
            _: &WlRegistry,
            _: wayland_client::protocol::wl_registry::Event,
            _: &GlobalListContents,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    fn lost<E>(_: E) -> HelperError {
        HelperError::Failed(LOST.into())
    }

    /// One virtual pointer and one virtual keyboard, kept for the life of the
    /// connection. Dropping it closes the connection, and the compositor lets
    /// go of whatever the two still held (guarantee G).
    pub struct WlInput {
        queue: EventQueue<Dummy>,
        state: Dummy,
        pointer: ZwlrVirtualPointerV1,
        keyboard: ZwpVirtualKeyboardV1,
        started: Instant,
        masks: ModMasks,
        depressed: u32,
        _keymap: File,
    }

    impl WlInput {
        pub fn connect(
            display: &Path,
            keymap_text: &str,
            masks: ModMasks,
        ) -> Result<Self, HelperError> {
            let stream = std::os::unix::net::UnixStream::connect(display)
                .map_err(|_| HelperError::Unreachable)?;
            let conn = Connection::from_socket(stream).map_err(|_| HelperError::Unreachable)?;
            let (globals, mut queue) =
                registry_queue_init::<Dummy>(&conn).map_err(|_| HelperError::Unreachable)?;
            let qh = queue.handle();
            let no = |what: &str| {
                HelperError::Failed(format!("This screen doesn't let me use the {what}."))
            };
            let seat: WlSeat = globals.bind(&qh, 1..=1, ()).map_err(|_| no("keyboard"))?;
            let pointer_manager: ZwlrVirtualPointerManagerV1 =
                globals.bind(&qh, 1..=2, ()).map_err(|_| no("mouse"))?;
            let keyboard_manager: ZwpVirtualKeyboardManagerV1 =
                globals.bind(&qh, 1..=1, ()).map_err(|_| no("keyboard"))?;
            let pointer = pointer_manager.create_virtual_pointer(None, &qh, ());
            let keyboard = keyboard_manager.create_virtual_keyboard(&seat, &qh, ());
            // The keymap goes in an anonymous file, NUL-terminated.
            // SAFETY: memfd_create returns a new descriptor or -1; a valid one is owned by the File.
            let fd = unsafe { libc::memfd_create(c"pikko-keymap".as_ptr(), libc::MFD_CLOEXEC) };
            if fd < 0 {
                return Err(HelperError::Failed(
                    "I couldn't set aside memory for the keyboard.".into(),
                ));
            }
            // SAFETY: `fd` is a valid descriptor nobody else owns.
            let mut file = unsafe { File::from_raw_fd(fd) };
            let mut bytes = keymap_text.as_bytes().to_vec();
            bytes.push(0);
            file.write_all(&bytes).map_err(lost)?;
            keyboard.keymap(1, file.as_fd(), bytes.len() as u32);
            queue.roundtrip(&mut Dummy).map_err(lost)?;
            Ok(Self {
                queue,
                state: Dummy,
                pointer,
                keyboard,
                started: Instant::now(),
                masks,
                depressed: 0,
                _keymap: file,
            })
        }

        fn ms(&self) -> u32 {
            self.started.elapsed().as_millis() as u32
        }
    }

    impl RawDevice for WlInput {
        fn motion_abs(&mut self, x: u32, y: u32, w: u32, h: u32) -> Result<(), HelperError> {
            self.pointer.motion_absolute(self.ms(), x, y, w, h);
            self.pointer.frame();
            Ok(())
        }

        fn button(&mut self, code: u32, down: bool) -> Result<(), HelperError> {
            let state = if down {
                ButtonState::Pressed
            } else {
                ButtonState::Released
            };
            self.pointer.button(self.ms(), code, state);
            self.pointer.frame();
            Ok(())
        }

        fn scroll(&mut self, vertical: i32, horizontal: i32) -> Result<(), HelperError> {
            let t = self.ms();
            self.pointer.axis_source(AxisSource::Wheel);
            // Wayland counts down and right as positive; three lines are one wheel click.
            for (axis, lines) in [
                (Axis::VerticalScroll, vertical),
                (Axis::HorizontalScroll, horizontal),
            ] {
                if lines == 0 {
                    continue;
                }
                let discrete = -(lines / 3);
                self.pointer
                    .axis_discrete(t, axis, f64::from(-lines) * 5.0, discrete);
            }
            self.pointer.frame();
            Ok(())
        }

        fn key(&mut self, code: u32, down: bool) -> Result<(), HelperError> {
            self.keyboard.key(self.ms(), code, u32::from(down));
            let bit = match code {
                KEY_LEFTSHIFT | 54 => self.masks.shift,
                KEY_LEFTCTRL | 97 => self.masks.ctrl,
                KEY_RIGHTALT => self.masks.altgr,
                _ => return Ok(()),
            };
            if down {
                self.depressed |= bit;
            } else {
                self.depressed &= !bit;
            }
            self.keyboard.modifiers(self.depressed, 0, 0, 0);
            Ok(())
        }

        fn sync(&mut self) -> Result<(), HelperError> {
            self.queue
                .roundtrip(&mut self.state)
                .map(|_| ())
                .map_err(lost)
        }
    }

    impl Drop for WlInput {
        fn drop(&mut self) {
            self.pointer.destroy();
            self.keyboard.destroy();
            let _ = self.queue.roundtrip(&mut self.state);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pikko::keymap::{KeyLookup, fakes::qwerty, key_plan, type_plan};
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Debug, Clone, PartialEq)]
    enum Ev {
        Move(u32, u32, u32, u32),
        Button(u32, bool),
        Key(u32, bool),
        Scroll(i32, i32),
        Sync,
    }

    /// Records everything; fails `key` or `button` after `fail_after` calls.
    #[derive(Clone, Default)]
    struct Rec {
        log: Rc<RefCell<Vec<Ev>>>,
        fail_keys_from: Rc<RefCell<Option<usize>>>,
        trip_on_key: Rc<RefCell<Option<(usize, BreakFlag)>>>,
        keys_seen: Rc<RefCell<usize>>,
    }

    impl Rec {
        fn evs(&self) -> Vec<Ev> {
            self.log.borrow().clone()
        }
    }

    impl RawDevice for Rec {
        fn motion_abs(&mut self, x: u32, y: u32, w: u32, h: u32) -> Result<(), HelperError> {
            self.log.borrow_mut().push(Ev::Move(x, y, w, h));
            Ok(())
        }
        fn button(&mut self, code: u32, down: bool) -> Result<(), HelperError> {
            self.log.borrow_mut().push(Ev::Button(code, down));
            Ok(())
        }
        fn scroll(&mut self, v: i32, h: i32) -> Result<(), HelperError> {
            self.log.borrow_mut().push(Ev::Scroll(v, h));
            Ok(())
        }
        fn key(&mut self, code: u32, down: bool) -> Result<(), HelperError> {
            let n = {
                let mut seen = self.keys_seen.borrow_mut();
                *seen += 1;
                *seen
            };
            if let Some(from) = *self.fail_keys_from.borrow()
                && n >= from
                && down
            {
                return Err(HelperError::Failed("device error".into()));
            }
            if let Some((at, flag)) = &*self.trip_on_key.borrow()
                && n == *at
            {
                flag.trip();
            }
            self.log.borrow_mut().push(Ev::Key(code, down));
            Ok(())
        }
        fn sync(&mut self) -> Result<(), HelperError> {
            self.log.borrow_mut().push(Ev::Sync);
            Ok(())
        }
    }

    fn screens() -> Vec<Rect> {
        vec![Rect {
            x: 0.0,
            y: 0.0,
            width: 1280.0,
            height: 720.0,
        }]
    }

    fn pad(rec: &Rec, flag: &BreakFlag) -> Pad<Rec> {
        let mut p = Pad::new(rec.clone(), flag.clone());
        p.drag_step = Duration::ZERO;
        p.settle = Duration::ZERO;
        p
    }

    /// Key down/up counts balance in the recorded log.
    fn nothing_held(evs: &[Ev]) -> bool {
        let mut keys: Vec<u32> = Vec::new();
        let mut buttons: Vec<u32> = Vec::new();
        for e in evs {
            match e {
                Ev::Key(k, true) => keys.push(*k),
                Ev::Key(k, false) => keys.retain(|h| h != k),
                Ev::Button(b, true) => buttons.push(*b),
                Ev::Button(b, false) => buttons.retain(|h| h != b),
                _ => {}
            }
        }
        keys.is_empty() && buttons.is_empty()
    }

    #[test]
    fn break_flag_stops_a_long_type_between_chunks() {
        let (rec, flag) = (Rec::default(), BreakFlag::new());
        // The flag trips while the first chunk's last key goes down.
        *rec.trip_on_key.borrow_mut() = Some((39, flag.clone()));
        let mut p = pad(&rec, &flag);
        let q = qwerty();
        let steps = type_plan(&"a".repeat(100), &q);
        assert_eq!(steps.len(), 5);
        let err = p.type_steps(&steps, &mut |_| Ok(())).unwrap_err();
        assert_eq!(err, HelperError::Failed(STOPPED.into()));
        let downs = rec
            .evs()
            .iter()
            .filter(|e| matches!(e, Ev::Key(_, true)))
            .count();
        assert!(
            downs <= 20,
            "the second chunk was typed: {downs} keys went down"
        );
        assert!(nothing_held(&rec.evs()));
    }

    #[test]
    fn a_long_type_runs_to_the_end_when_nothing_stops_it() {
        let (rec, flag) = (Rec::default(), BreakFlag::new());
        let mut p = pad(&rec, &flag);
        let steps = type_plan(&"a".repeat(100), &qwerty());
        p.type_steps(&steps, &mut |_| Ok(())).unwrap();
        assert_eq!(
            rec.evs()
                .iter()
                .filter(|e| matches!(e, Ev::Key(_, true)))
                .count(),
            100
        );
    }

    #[test]
    fn release_all_runs_on_error_and_on_break() {
        // An error in the middle of a chord: the modifier that went down comes up.
        let (rec, flag) = (Rec::default(), BreakFlag::new());
        let mut p = pad(&rec, &flag);
        let q = qwerty();
        let plan = key_plan("cmd+c", &q).unwrap();
        *rec.fail_keys_from.borrow_mut() = Some(2); // Ctrl goes down, then C fails
        assert!(p.keys(&plan).is_err());
        assert!(nothing_held(&rec.evs()), "{:?}", rec.evs());
        assert!(
            rec.evs().contains(&Ev::Key(29, false)),
            "Ctrl was not released"
        );
        assert_eq!(p.held(), (0, 0));

        // A break during a drag: the button comes up before the error returns.
        let (rec, flag) = (Rec::default(), BreakFlag::new());
        let mut p = pad(&rec, &flag);
        flag.trip();
        let err = p
            .drag(
                Point { x: 10.0, y: 10.0 },
                Point { x: 400.0, y: 300.0 },
                &screens(),
            )
            .unwrap_err();
        assert_eq!(err, HelperError::Failed(STOPPED.into()));
        assert!(nothing_held(&rec.evs()), "{:?}", rec.evs());
        assert!(rec.evs().contains(&Ev::Button(BTN_LEFT, false)));

        // A clean exit lets go of what is still held.
        let (rec, flag) = (Rec::default(), BreakFlag::new());
        {
            let mut p = pad(&rec, &flag);
            p.buttons.push(BTN_LEFT);
            p.keys.push(30);
        }
        assert!(rec.evs().contains(&Ev::Button(BTN_LEFT, false)));
        assert!(rec.evs().contains(&Ev::Key(30, false)));
    }

    #[test]
    fn a_point_outside_every_screen_is_refused_not_clamped() {
        let (rec, flag) = (Rec::default(), BreakFlag::new());
        let mut p = pad(&rec, &flag);
        let off = Point { x: 5000.0, y: 10.0 };
        for r in [
            p.pointer_move_abs(off, &screens()),
            p.click(off, Button::Left, 1, &screens()),
            p.drag(Point { x: 1.0, y: 1.0 }, off, &screens()),
            p.scroll(Some(off), Dir::Down, 1, &screens()),
        ] {
            assert_eq!(r.unwrap_err(), HelperError::Failed(OFF_SCREEN.into()));
        }
        assert!(
            !rec.evs()
                .iter()
                .any(|e| matches!(e, Ev::Move(..) | Ev::Button(..))),
            "{:?}",
            rec.evs()
        );
    }

    #[test]
    fn clicks_and_drags_send_the_right_events() {
        let (rec, flag) = (Rec::default(), BreakFlag::new());
        let mut p = pad(&rec, &flag);
        // Two screens side by side: positions are relative to the layout's corner.
        let two = vec![
            Rect {
                x: -1280.0,
                y: 0.0,
                width: 1280.0,
                height: 720.0,
            },
            Rect {
                x: 0.0,
                y: 0.0,
                width: 1280.0,
                height: 720.0,
            },
        ];
        p.click(
            Point {
                x: -1180.0,
                y: 20.0,
            },
            Button::Right,
            2,
            &two,
        )
        .unwrap();
        let evs = rec.evs();
        assert_eq!(evs[0], Ev::Move(100, 20, 2560, 720));
        let clicks: Vec<&Ev> = evs.iter().filter(|e| matches!(e, Ev::Button(..))).collect();
        assert_eq!(clicks.len(), 4);
        assert_eq!(*clicks[0], Ev::Button(BTN_RIGHT, true));

        let (rec, flag) = (Rec::default(), BreakFlag::new());
        let mut p = pad(&rec, &flag);
        p.drag(
            Point { x: 10.0, y: 10.0 },
            Point { x: 130.0, y: 10.0 },
            &screens(),
        )
        .unwrap();
        let moves = rec
            .evs()
            .iter()
            .filter(|e| matches!(e, Ev::Move(..)))
            .count();
        assert_eq!(moves, 1 + DRAG_STEPS);
        assert!(nothing_held(&rec.evs()));
    }

    #[test]
    fn a_failing_insert_fails_the_whole_type_with_the_plain_words() {
        let (rec, flag) = (Rec::default(), BreakFlag::new());
        let mut p = pad(&rec, &flag);
        let steps = type_plan("தமிழ்", &qwerty());
        let err = p
            .type_steps(&steps, &mut |_| Err("not editable".into()))
            .unwrap_err();
        assert_eq!(err, HelperError::Failed(CANT_TYPE.into()));
        let _ = qwerty().key_named("enter");
    }

    #[test]
    fn the_layout_box_spans_every_screen() {
        assert_eq!(layout_box(&[]), None);
        let two = [
            Rect {
                x: -100.0,
                y: 0.0,
                width: 100.0,
                height: 50.0,
            },
            Rect {
                x: 0.0,
                y: 10.0,
                width: 200.0,
                height: 60.0,
            },
        ];
        assert_eq!(layout_box(&two), Some((-100.0, 0.0, 300.0, 70.0)));
    }
}
