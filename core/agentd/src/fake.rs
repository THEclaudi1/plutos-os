//! A pretend system for tests: canned answers instead of real programs, and a
//! small home folder with a few things to clean up.

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use pikko_agent::model::{ChatClient, ModelError, Msg, Reply};
use pikko_agent::tool::ToolError;
use pikko_agent::tools::media::{MediaCmd, MediaControl};
use pikko_agent::undo::{CommandRunner, UndoError};
use serde_json::Value;

pub struct FakeSystem;

impl CommandRunner for FakeSystem {
    fn run(&self, argv: &[&str]) -> Result<String, UndoError> {
        Ok(match argv {
            ["brightnessctl", "-m"] => "fake,backlight,500,50%,1000".to_string(),
            ["wpctl", "get-volume", ..] => "Volume: 0.50".to_string(),
            [
                "gsettings",
                "get",
                "org.gnome.desktop.interface",
                "text-scaling-factor",
            ] => "1.0".to_string(),
            _ => String::new(),
        })
    }
}

pub fn seed_home(home: &Path) -> std::io::Result<()> {
    let installer = home.join("Downloads/setup.deb");
    fs::create_dir_all(installer.parent().unwrap())?;
    fs::write(&installer, vec![1u8; 4096])?;
    fs::OpenOptions::new()
        .write(true)
        .open(&installer)?
        .set_modified(SystemTime::now() - Duration::from_secs(45 * 86_400))?;
    // Two pdfs for the file search.
    fs::create_dir_all(home.join("Documents/School"))?;
    fs::write(home.join("Documents/report.pdf"), vec![4u8; 1500])?;
    fs::write(home.join("Documents/School/invoice.pdf"), vec![5u8; 700])?;
    fs::create_dir_all(home.join(".cache/thumbnails"))?;
    fs::write(home.join(".cache/thumbnails/a.png"), vec![2u8; 8192])?;
    fs::create_dir_all(home.join(".local/share/Trash/files"))?;
    fs::write(
        home.join(".local/share/Trash/files/old.iso"),
        vec![3u8; 2048],
    )?;
    Ok(())
}

/// The canned answer to a `SuggestCommand` for `# find big files`, or `None`
/// for any other request.
fn canned_suggestion(messages: &[Msg]) -> Option<Reply> {
    let is_suggest = messages.first().is_some_and(|m| {
        m.content
            .starts_with("Suggest one single-line shell command")
    });
    let asked = messages
        .last()?
        .content
        .trim()
        .trim_start_matches('#')
        .trim()
        .to_lowercase();
    (is_suggest && asked == "find big files").then(|| {
        Reply::Text(
            r#"{"command":"du -ah ~/Downloads | sort -rh | head -n 10","parts":[{"bit":"du -ah ~/Downloads","means":"measure the size of everything in Downloads"},{"bit":"sort -rh","means":"put the biggest first"},{"bit":"head -n 10","means":"keep only the first ten lines"}]}"#
                .into(),
        )
    })
}

/// A pretend cloud that answers every request the same way, in this process.
/// Nothing goes over the network.
pub struct FakeCloud;

#[async_trait]
impl ChatClient for FakeCloud {
    async fn chat(&self, messages: &[Msg], _tools: &[Value]) -> Result<Reply, ModelError> {
        Ok(canned_suggestion(messages)
            .unwrap_or_else(|| Reply::Text("(pretend cloud reply)".into())))
    }
}

/// A pretend model on this device: it only knows the canned suggestion, and
/// is "not running" for everything else, as before.
pub struct FakeLocal;

#[async_trait]
impl ChatClient for FakeLocal {
    async fn chat(&self, messages: &[Msg], _tools: &[Value]) -> Result<Reply, ModelError> {
        if let Some(calls) = scripted_job_calls(messages) {
            return Ok(calls);
        }
        canned_suggestion(messages).ok_or(ModelError::Unreachable)
    }
}

/// Debug builds only: a standing job's run is answered with the tool calls in
/// the JSON file `PIKKO_TEST_JOB_SCRIPT` names (an array of
/// `{"tool": ..., "args": {...}}`), so a test can drive a real run.
fn scripted_job_calls(messages: &[Msg]) -> Option<Reply> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let path = std::env::var_os("PIKKO_TEST_JOB_SCRIPT")?;
    // A job with a grant works in a loop: once the steps' results are sent
    // back, the pretend model answers in words.
    if messages
        .last()
        .is_some_and(|m| m.content.starts_with("Results of the steps you asked for"))
        && messages
            .iter()
            .any(|m| m.content.starts_with("You are running a standing job"))
    {
        return Some(Reply::Text("Tidied.".into()));
    }
    let is_job = messages
        .last()
        .is_some_and(|m| m.content.starts_with("You are running a standing job"));
    if !is_job {
        return None;
    }
    let text = fs::read_to_string(path).ok()?;
    let calls: Vec<pikko_agent::tool::ToolCall> = serde_json::from_str(&text).ok()?;
    Some(Reply::ToolCalls(calls))
}

/// A pretend music player that always answers. Nothing is played.
pub struct FakeMedia;

#[async_trait]
impl MediaControl for FakeMedia {
    async fn send(&self, cmd: MediaCmd) -> Result<String, ToolError> {
        Ok(cmd.done_message().into())
    }
}

/// A pretend on-device model that gives the same answer to every request
/// (window grouping tests). Nothing is run.
pub struct ScriptedLocal(pub String);

#[async_trait]
impl ChatClient for ScriptedLocal {
    async fn chat(&self, _messages: &[Msg], _tools: &[Value]) -> Result<Reply, ModelError> {
        Ok(Reply::Text(self.0.clone()))
    }
}

/// A pretend screen-reading model (test builds only). It writes the picture it
/// was given to `dump/last.png`: the only way a screenshot reaches disk.
#[cfg(feature = "test-hooks")]
pub struct FakeVision {
    pub dump: Option<std::path::PathBuf>,
    pub text: String,
    pub delay: Duration,
}

#[cfg(feature = "test-hooks")]
impl FakeVision {
    /// Writes the element list the model was shown to `dump/outline.txt`, if a dump folder was asked for.
    fn dump_outline(&self, outline: &str) {
        if let Some(dir) = &self.dump {
            let _ = fs::create_dir_all(dir);
            let _ = fs::write(dir.join("outline.txt"), outline);
        }
    }

    /// Writes the picture to `dump/last.png`, if a dump folder was asked for.
    fn dump_picture(&self, screenshot_png: &[u8]) {
        if let Some(dir) = &self.dump {
            let _ = fs::create_dir_all(dir);
            // Written whole, then moved into place, so a reader never sees half a picture.
            let tmp = dir.join(".last.png.tmp");
            if fs::write(&tmp, screenshot_png).is_ok() {
                let _ = fs::rename(&tmp, dir.join("last.png"));
            }
        }
    }
}

#[cfg(feature = "test-hooks")]
#[async_trait]
impl pikko_agent::computer::VisionModel for FakeVision {
    async fn next_action(
        &self,
        _goal: &str,
        _screenshot_png: &[u8],
        _outline: &str,
        _history: &[String],
    ) -> Result<(String, Value), ModelError> {
        Err(ModelError::BadReply)
    }

    async fn describe(&self, screenshot_png: &[u8], _outline: &str) -> Result<String, ModelError> {
        self.dump_picture(screenshot_png);
        if !self.delay.is_zero() {
            tokio::time::sleep(self.delay).await;
        }
        Ok(self.text.clone())
    }
}

/// The pretend model for `do`: the actions of a script file, one per model
/// call, from a JSON array of `{ "tool": ..., "args": {...}, "repeat": N }`.
/// A step's args may name an element on screen instead of giving its id:
/// `"element_name": "Apply"` (and `"role": "AXButton"` to choose between
/// same-named things) is turned into `"element": <id>` from the outline the
/// session showed the model. `repeat` plays a step N times. Looks are answered
/// by the plain pretend model; the picture each step was shown is dumped like
/// a look's (`--fake-vision-dump`).
#[cfg(feature = "test-hooks")]
pub struct ScriptedVision {
    steps: std::sync::Mutex<std::collections::VecDeque<(String, Value)>>,
    pub looks: FakeVision,
    /// Each model call for an action takes this long to answer (a slow model).
    step_delay: Duration,
}

#[cfg(feature = "test-hooks")]
impl ScriptedVision {
    /// Reads the script. Errors are words for the person running the test.
    pub fn load(file: &Path, looks: FakeVision) -> Result<Self, String> {
        let text = fs::read_to_string(file).map_err(|e| format!("--fake-vision-script: {e}"))?;
        let steps: Vec<Value> =
            serde_json::from_str(&text).map_err(|e| format!("--fake-vision-script: {e}"))?;
        let mut queue = std::collections::VecDeque::new();
        for step in steps {
            let tool = step
                .get("tool")
                .and_then(Value::as_str)
                .ok_or_else(|| "--fake-vision-script: every step needs a \"tool\"".to_string())?;
            let args = step
                .get("args")
                .cloned()
                .filter(|a| !a.is_null())
                .unwrap_or_else(|| serde_json::json!({}));
            let repeat = step.get("repeat").and_then(Value::as_u64).unwrap_or(1);
            for _ in 0..repeat {
                queue.push_back((tool.to_string(), args.clone()));
            }
        }
        Ok(Self {
            steps: std::sync::Mutex::new(queue),
            looks,
            step_delay: Duration::ZERO,
        })
    }

    /// Makes every model call for an action take `delay` before it answers.
    pub fn with_step_delay(mut self, delay: Duration) -> Self {
        self.step_delay = delay;
        self
    }
}

/// The id of the first outline entry called `name` (with role `role`, when given).
/// An entry reads `<id> <role> "<name>" at x,y size WxH in "<window>"`.
#[cfg(feature = "test-hooks")]
fn outline_id(outline: &str, name: &str, role: Option<&str>) -> Option<String> {
    outline.lines().find_map(|line| {
        let (id, rest) = line.split_once(' ')?;
        let (entry_role, rest) = rest.split_once(" \"")?;
        let (entry_name, _) = rest.split_once("\" at ")?;
        (entry_name == name && role.is_none_or(|r| r == entry_role)).then(|| id.to_string())
    })
}

/// Turns `element_name` (and `role`) in `args` into `element`.
#[cfg(feature = "test-hooks")]
fn resolve_names(args: &mut Value, outline: &str) -> Result<(), String> {
    let Some(name) = args
        .get("element_name")
        .and_then(Value::as_str)
        .map(str::to_string)
    else {
        return Ok(());
    };
    let role = args.get("role").and_then(Value::as_str).map(str::to_string);
    let id = outline_id(outline, &name, role.as_deref())
        .ok_or_else(|| format!("script: \"{name}\" is not in the outline the model was shown"))?;
    if let Some(obj) = args.as_object_mut() {
        obj.remove("element_name");
        obj.remove("role");
        obj.insert("element".into(), Value::String(id));
    }
    Ok(())
}

#[cfg(feature = "test-hooks")]
#[async_trait]
impl pikko_agent::computer::VisionModel for ScriptedVision {
    async fn next_action(
        &self,
        _goal: &str,
        screenshot_png: &[u8],
        outline: &str,
        _history: &[String],
    ) -> Result<(String, Value), ModelError> {
        self.looks.dump_picture(screenshot_png);
        self.looks.dump_outline(outline);
        if !self.step_delay.is_zero() {
            tokio::time::sleep(self.step_delay).await;
        }
        let next = self
            .steps
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front();
        let (tool, mut args) = next.ok_or(ModelError::BadReply)?;
        match resolve_names(&mut args, outline) {
            Ok(()) => Ok((tool, args)),
            Err(reason) => Ok((
                "computer__session__give_up".into(),
                serde_json::json!({ "reason": reason }),
            )),
        }
    }

    async fn describe(&self, screenshot_png: &[u8], outline: &str) -> Result<String, ModelError> {
        self.looks.describe(screenshot_png, outline).await
    }
}

/// The pretend model as the cloud model; the "This device only" switch is the real one.
#[cfg(feature = "test-hooks")]
pub struct FakeVisionSource {
    pub handle: pikko_agent::model::VisionHandle,
    pub model: std::sync::Arc<dyn pikko_agent::computer::VisionModel>,
}

#[cfg(feature = "test-hooks")]
#[async_trait]
impl pikko_agent::computer::service::VisionSource for FakeVisionSource {
    fn device_only(&self) -> bool {
        self.handle.is_device_only()
    }
    async fn cloud_route(
        &self,
    ) -> Result<pikko_agent::model::VisionRoute, pikko_agent::model::VisionSetupError> {
        Ok(pikko_agent::model::VisionRoute {
            model: self.model.clone(),
            budget: std::sync::Arc::new(pikko_agent::computer::NoBudget),
            used: pikko_agent::model::Used::Cloud,
        })
    }
}

#[cfg(all(test, feature = "test-hooks"))]
mod scripted_tests {
    use super::*;
    use pikko_agent::computer::VisionModel;
    use serde_json::json;

    const OUTLINE: &str = "e1 label \"Bluetooth\" at 10,10 size 50x20 in \"Practice Settings\"\n\
        e2 switch \"Bluetooth\" at 80,10 size 50x20 in \"Practice Settings\"\n\
        e3 button \"Apply\" at 10,50 size 60x30 in \"Practice Settings\"\n\
        e4 password text \"Password\" at 10,90 size 100x20 in \"Practice Sign in\" [password box]";

    fn vision(script: &str) -> ScriptedVision {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("s.json");
        fs::write(&file, script).unwrap();
        let looks = FakeVision {
            dump: None,
            text: String::new(),
            delay: Duration::ZERO,
        };
        ScriptedVision::load(&file, looks).unwrap()
    }

    async fn next(v: &ScriptedVision) -> (String, Value) {
        v.next_action("goal", b"", OUTLINE, &[]).await.unwrap()
    }

    #[tokio::test]
    async fn element_name_becomes_the_outline_id() {
        let v = vision(r#"[{"tool":"computer__pointer__click","args":{"element_name":"Apply"}}]"#);
        let (tool, args) = next(&v).await;
        assert_eq!(tool, "computer__pointer__click");
        assert_eq!(args, json!({"element": "e3"}));
    }

    #[tokio::test]
    async fn role_picks_between_same_named_elements() {
        let v = vision(
            r#"[{"tool":"computer__pointer__click","args":{"element_name":"Bluetooth","role":"switch"}},
                {"tool":"computer__pointer__click","args":{"element_name":"Password","role":"password text"}}]"#,
        );
        assert_eq!(next(&v).await.1, json!({"element": "e2"}));
        assert_eq!(next(&v).await.1, json!({"element": "e4"}));
    }

    #[tokio::test]
    async fn a_name_not_on_screen_gives_up_in_words() {
        let v = vision(
            r#"[{"tool":"computer__pointer__click","args":{"element_name":"Delete all files"}}]"#,
        );
        let (tool, args) = next(&v).await;
        assert_eq!(tool, "computer__session__give_up");
        assert!(
            args["reason"]
                .as_str()
                .unwrap()
                .contains("Delete all files"),
            "{args}"
        );
    }

    #[tokio::test]
    async fn repeat_plays_a_step_that_many_times_then_the_script_runs_out() {
        let v = vision(r#"[{"tool":"computer__screen__look","repeat":3}]"#);
        for _ in 0..3 {
            assert_eq!(next(&v).await.0, "computer__screen__look");
        }
        assert!(v.next_action("g", b"", OUTLINE, &[]).await.is_err());
    }

    #[tokio::test]
    async fn a_step_delay_holds_each_model_call() {
        let v = vision(r#"[{"tool":"computer__screen__look","repeat":2}]"#)
            .with_step_delay(Duration::from_millis(60));
        let t0 = std::time::Instant::now();
        next(&v).await;
        next(&v).await;
        assert!(
            t0.elapsed() >= Duration::from_millis(120),
            "{:?}",
            t0.elapsed()
        );
        let quick = vision(r#"[{"tool":"computer__screen__look"}]"#);
        let t0 = std::time::Instant::now();
        next(&quick).await;
        assert!(t0.elapsed() < Duration::from_millis(60));
    }

    #[tokio::test]
    async fn plain_args_pass_through_untouched() {
        let v = vision(
            r#"[{"tool":"computer__keyboard__type","args":{"text":"hi"}},{"tool":"computer__session__done","args":{"summary":"ok"}}]"#,
        );
        assert_eq!(
            next(&v).await,
            ("computer__keyboard__type".into(), json!({"text": "hi"}))
        );
        assert_eq!(next(&v).await.0, "computer__session__done");
    }

    #[tokio::test]
    async fn the_picture_the_model_saw_is_dumped() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("s.json");
        fs::write(&file, r#"[{"tool":"computer__screen__look"}]"#).unwrap();
        let dump = dir.path().join("dump");
        let looks = FakeVision {
            dump: Some(dump.clone()),
            text: String::new(),
            delay: Duration::ZERO,
        };
        let v = ScriptedVision::load(&file, looks).unwrap();
        v.next_action("g", b"PNGBYTES", OUTLINE, &[]).await.unwrap();
        assert_eq!(fs::read(dump.join("last.png")).unwrap(), b"PNGBYTES");
    }
}
