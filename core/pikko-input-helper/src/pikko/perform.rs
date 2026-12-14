//! Every action the helper performs (Task 30), decided in one place that the
//! pure tests can reach: the shell is asked first (R5), then Pikko's own
//! surfaces are kept out of reach, then the points are found against the
//! layout as it is now. The live parts (the virtual devices, the accessibility
//! read) sit behind `Surface`.

use async_trait::async_trait;
use pikko_agent::computer::{
    Button, ComputerAction, Dir, Element, HelperError, NeverShow, Point, Rect, Target,
};

use super::elements::{self, GuardState, ShellGuard};
use crate::logic;

/// What a person hears when the action would have touched Pikko's own window.
pub const PIKKO_OWN: &str = "That belongs to Plutos, so I didn't touch it.";
const NOT_FOUND: &str = "I can't find that on screen.";
const CANT_OPEN: &str = "I can't open that.";

/// One input action, with every point already found.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    Click(Point, Button, u8),
    Drag(Point, Point),
    Scroll(Option<Point>, Dir, u8),
    Type(String),
    Press(String),
}

/// The live side of the helper.
#[async_trait]
pub trait Surface: Send + Sync {
    /// What the person never wants shown or touched.
    fn never_show(&self) -> &NeverShow;
    /// Called once the shell has allowed the action and before it starts.
    async fn begin(&self) {}
    /// The screens as they are right now.
    async fn screens(&self) -> Result<Vec<Rect>, HelperError>;
    /// The elements, read after the guard answered.
    async fn elements(
        &self,
        state: &GuardState,
        screens: &[Rect],
    ) -> Result<Vec<Element>, HelperError>;
    /// Does the action with the points found.
    async fn run(&self, act: Act, screens: Vec<Rect>) -> Result<(), HelperError>;
}

fn own() -> HelperError {
    HelperError::Failed(PIKKO_OWN.into())
}

fn in_protected(state: &GuardState, p: Point) -> bool {
    state.protected.iter().any(|r| r.rect.contains(p))
}

/// A drag is refused if it starts, ends or passes through Pikko's surfaces.
fn drag_touches_protected(state: &GuardState, from: Point, to: Point) -> bool {
    !state.protected.is_empty()
        && logic::drag_path(from, to, 64)
            .into_iter()
            .chain([from, to])
            .any(|p| in_protected(state, p))
}

fn find<'a>(
    list: &'a [Element],
    id: &pikko_agent::computer::ElementId,
) -> Result<&'a Element, HelperError> {
    list.iter()
        .find(|e| e.id == *id)
        .ok_or_else(|| HelperError::Failed(NOT_FOUND.into()))
}

/// Does `a`. Look, Done, GiveUp and AskUser are the daemon's own and need
/// nothing here. No shell, or one that doesn't answer, means nothing happens.
pub async fn perform(
    guard: &dyn ShellGuard,
    surface: &dyn Surface,
    a: &ComputerAction,
) -> Result<(), HelperError> {
    if matches!(
        a,
        ComputerAction::Look { .. }
            | ComputerAction::Done { .. }
            | ComputerAction::GiveUp { .. }
            | ComputerAction::AskUser { .. }
    ) {
        return Ok(());
    }
    let state = elements::check(guard).await?;
    if state.system_prompt {
        return Err(own());
    }
    if let ComputerAction::OpenApp { name } = a {
        // The shell opens it by name; the helper never runs a command.
        if !logic::app_name_ok(name) {
            return Err(HelperError::Failed(CANT_OPEN.into()));
        }
        return guard.open_app(name.trim()).await;
    }
    if state.protected_focus
        && matches!(
            a,
            ComputerAction::Type { .. } | ComputerAction::Press { .. }
        )
    {
        return Err(own());
    }
    surface.begin().await;
    // The layout is read now, so a screen unplugged since the last look is gone.
    let screens = surface.screens().await?;
    let checked = |p: Point| -> Result<Point, HelperError> {
        if in_protected(&state, p) {
            return Err(own());
        }
        if !logic::on_a_screen(p, &screens) {
            return Err(HelperError::Failed(super::input::OFF_SCREEN.into()));
        }
        Ok(p)
    };
    let act = match a {
        ComputerAction::Click {
            target: Target::Element(id),
            button,
            count,
        } => {
            let list = surface.elements(&state, &screens).await?;
            let e = find(&list, id)?;
            if let Some(refused) = logic::refuse_hidden_target(e, surface.never_show()) {
                return Err(refused);
            }
            Act::Click(checked(logic::centre(&e.frame))?, *button, *count)
        }
        ComputerAction::Click {
            target: Target::Point(p),
            button,
            count,
        } => Act::Click(checked(*p)?, *button, *count),
        ComputerAction::Drag { from, to } => {
            let (from, to) = (checked(*from)?, checked(*to)?);
            if drag_touches_protected(&state, from, to) {
                return Err(own());
            }
            Act::Drag(from, to)
        }
        ComputerAction::Scroll {
            dir,
            amount,
            element,
        } => {
            let at = match element {
                Some(id) => {
                    let list = surface.elements(&state, &screens).await?;
                    Some(checked(logic::centre(&find(&list, id)?.frame))?)
                }
                None => None,
            };
            Act::Scroll(at, *dir, *amount)
        }
        ComputerAction::Type { text } => {
            logic::type_chunks(text)?; // the cap, and no control characters
            Act::Type(text.clone())
        }
        ComputerAction::Press { combo } => Act::Press(combo.clone()),
        _ => {
            return Err(HelperError::Failed(
                "That isn't something I do on screen.".into(),
            ));
        }
    };
    surface.run(act, screens).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pikko::elements::{FakeGuard, ProtectedRect};
    use pikko_agent::computer::ElementId;
    use std::sync::Mutex;

    fn r(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect {
            x,
            y,
            width: w,
            height: h,
        }
    }
    fn pt(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    struct FakeSurface {
        screens: Mutex<Vec<Rect>>,
        elements: Vec<Element>,
        ran: Mutex<Vec<Act>>,
        never: NeverShow,
    }
    impl FakeSurface {
        fn new(elements: Vec<Element>) -> Self {
            Self {
                screens: Mutex::new(vec![r(0.0, 0.0, 1440.0, 900.0)]),
                elements,
                ran: Mutex::new(vec![]),
                never: NeverShow::default(),
            }
        }
        fn ran(&self) -> Vec<Act> {
            self.ran.lock().unwrap().clone()
        }
    }
    #[async_trait]
    impl Surface for FakeSurface {
        fn never_show(&self) -> &NeverShow {
            &self.never
        }
        async fn screens(&self) -> Result<Vec<Rect>, HelperError> {
            Ok(self.screens.lock().unwrap().clone())
        }
        async fn elements(&self, _: &GuardState, _: &[Rect]) -> Result<Vec<Element>, HelperError> {
            Ok(self.elements.clone())
        }
        async fn run(&self, act: Act, _: Vec<Rect>) -> Result<(), HelperError> {
            self.ran.lock().unwrap().push(act);
            Ok(())
        }
    }

    fn el(id: &str, secure: bool, frame: Rect) -> Element {
        Element {
            id: ElementId(id.into()),
            role: "AXButton".into(),
            name: id.into(),
            frame,
            secure,
            enabled: true,
            app_bundle: "org.pikkoos.CcPractice".into(),
            window_title: "Practice".into(),
            default_button: false,
            default_button_unknown: false,
        }
    }
    fn card() -> GuardState {
        GuardState {
            protected: vec![ProtectedRect {
                rect: r(500.0, 400.0, 300.0, 200.0),
                what: "approval card".into(),
            }],
            ..GuardState::default()
        }
    }
    fn click(p: Point) -> ComputerAction {
        ComputerAction::Click {
            target: Target::Point(p),
            button: Button::Left,
            count: 1,
        }
    }
    fn words(e: HelperError) -> String {
        match e {
            HelperError::Failed(w) => w,
            other => format!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn click_inside_protected_rect_refused() {
        let (g, s) = (FakeGuard::new(card()), FakeSurface::new(vec![]));
        let err = perform(&g, &s, &click(pt(600.0, 500.0))).await.unwrap_err();
        assert_eq!(words(err), PIKKO_OWN);
        assert!(s.ran().is_empty());
        // Outside the card it goes through.
        perform(&g, &s, &click(pt(100.0, 100.0))).await.unwrap();
        assert_eq!(s.ran(), vec![Act::Click(pt(100.0, 100.0), Button::Left, 1)]);
        // A drag that starts, ends or crosses the card is refused too.
        for (a, b) in [
            (pt(600.0, 500.0), pt(10.0, 10.0)),
            (pt(10.0, 10.0), pt(600.0, 500.0)),
            (pt(100.0, 500.0), pt(1000.0, 500.0)),
        ] {
            let err = perform(&g, &s, &ComputerAction::Drag { from: a, to: b })
                .await
                .unwrap_err();
            assert_eq!(words(err), PIKKO_OWN);
        }
    }

    #[tokio::test]
    async fn type_while_protected_focus_refused() {
        let g = FakeGuard::new(GuardState {
            protected_focus: true,
            ..GuardState::default()
        });
        let s = FakeSurface::new(vec![]);
        let err = perform(
            &g,
            &s,
            &ComputerAction::Type {
                text: "hello".into(),
            },
        )
        .await
        .unwrap_err();
        assert_eq!(words(err), PIKKO_OWN);
        let err = perform(
            &g,
            &s,
            &ComputerAction::Press {
                combo: "enter".into(),
            },
        )
        .await
        .unwrap_err();
        assert_eq!(words(err), PIKKO_OWN);
        assert!(s.ran().is_empty());
        // A click elsewhere is not a keystroke into the surface.
        perform(&g, &s, &click(pt(5.0, 5.0))).await.unwrap();
    }

    #[tokio::test]
    async fn press_enter_while_system_prompt_refused() {
        let g = FakeGuard::new(GuardState {
            system_prompt: true,
            ..GuardState::default()
        });
        let s = FakeSurface::new(vec![]);
        for a in [
            ComputerAction::Press {
                combo: "enter".into(),
            },
            ComputerAction::Type { text: "x".into() },
            click(pt(5.0, 5.0)),
            ComputerAction::OpenApp {
                name: "Practice".into(),
            },
        ] {
            assert_eq!(words(perform(&g, &s, &a).await.unwrap_err()), PIKKO_OWN);
        }
        assert!(s.ran().is_empty() && g.opened().is_empty());
    }

    #[tokio::test]
    async fn locked_and_shared_use_the_check_words() {
        let s = FakeSurface::new(vec![]);
        let g = FakeGuard::new(GuardState {
            locked: true,
            ..GuardState::default()
        });
        assert_eq!(
            words(perform(&g, &s, &click(pt(5.0, 5.0))).await.unwrap_err()),
            "Your screen is locked, so I stopped."
        );
        let g = FakeGuard::new(GuardState {
            shared: true,
            ..GuardState::default()
        });
        let a = ComputerAction::OpenApp {
            name: "Practice".into(),
        };
        assert_eq!(
            words(perform(&g, &s, &a).await.unwrap_err()),
            "Your screen is being shared with someone else, so I stopped."
        );
        assert!(s.ran().is_empty() && g.opened().is_empty());
        assert!(
            perform(&FakeGuard::silent(), &s, &click(pt(5.0, 5.0)))
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn click_by_id_on_hidden_element_refused() {
        let s = FakeSurface::new(vec![
            el("pw", true, r(10.0, 10.0, 100.0, 30.0)),
            el("ok", false, r(200.0, 200.0, 100.0, 40.0)),
        ]);
        let g = FakeGuard::new(GuardState::default());
        let by_id = |id: &str| ComputerAction::Click {
            target: Target::Element(ElementId(id.into())),
            button: Button::Left,
            count: 1,
        };
        assert!(perform(&g, &s, &by_id("pw")).await.is_err());
        assert!(s.ran().is_empty());
        perform(&g, &s, &by_id("ok")).await.unwrap();
        assert_eq!(s.ran(), vec![Act::Click(pt(250.0, 220.0), Button::Left, 1)]);
        assert_eq!(
            words(perform(&g, &s, &by_id("gone")).await.unwrap_err()),
            "I can't find that on screen."
        );
    }

    #[tokio::test]
    async fn point_outside_layout_after_unplug_refused() {
        let s = FakeSurface::new(vec![]);
        s.screens
            .lock()
            .unwrap()
            .push(r(1440.0, 0.0, 1000.0, 800.0));
        let g = FakeGuard::new(GuardState::default());
        perform(&g, &s, &click(pt(2000.0, 300.0))).await.unwrap();
        // The second screen is unplugged: the layout is read again, so the same point is off screen.
        s.screens.lock().unwrap().pop();
        let err = perform(&g, &s, &click(pt(2000.0, 300.0)))
            .await
            .unwrap_err();
        assert_eq!(words(err), "That spot isn't on any screen.");
        assert_eq!(s.ran().len(), 1);
    }

    #[tokio::test]
    async fn open_app_goes_through_the_shell_and_never_a_command() {
        let (g, s) = (
            FakeGuard::new(GuardState::default()),
            FakeSurface::new(vec![]),
        );
        perform(
            &g,
            &s,
            &ComputerAction::OpenApp {
                name: "Practice".into(),
            },
        )
        .await
        .unwrap();
        assert_eq!(g.opened(), vec!["Practice".to_string()]);
        for bad in ["", "  ", "/usr/bin/xterm", "-a evil", "a\nb", "../x"] {
            let err = perform(&g, &s, &ComputerAction::OpenApp { name: bad.into() })
                .await
                .unwrap_err();
            assert_eq!(words(err), "I can't open that.", "{bad:?}");
        }
        assert_eq!(g.opened().len(), 1);
        assert!(s.ran().is_empty());
        // The no-op actions touch neither the shell nor the screen.
        perform(
            &FakeGuard::silent(),
            &s,
            &ComputerAction::Done {
                summary: "x".into(),
            },
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn type_cap_is_kept() {
        let (g, s) = (
            FakeGuard::new(GuardState::default()),
            FakeSurface::new(vec![]),
        );
        assert!(
            perform(
                &g,
                &s,
                &ComputerAction::Type {
                    text: "a".repeat(2001)
                }
            )
            .await
            .is_err()
        );
        perform(
            &g,
            &s,
            &ComputerAction::Type {
                text: "a".repeat(2000),
            },
        )
        .await
        .unwrap();
    }
}
