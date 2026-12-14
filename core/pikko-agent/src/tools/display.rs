use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{Value, json};

use super::{int_arg, run_argv, tool_error};
use crate::platform::Platform;
use crate::tool::{ActionPlan, Outcome, Registry, Tool, ToolError};
use crate::undo::CommandRunner;

const ACTION: &str = "display.brightness";
/// The screen must never be able to go black.
const MIN_BRIGHTNESS: i64 = 5;

pub fn register(reg: &mut Registry, platform: Platform, runner: Arc<dyn CommandRunner>) {
    reg.register(Box::new(SetBrightness {
        platform,
        runner: runner.clone(),
    }));
    reg.register(Box::new(AdjustBrightness {
        platform,
        runner: runner.clone(),
    }));
    reg.register(Box::new(AdjustTextScale { platform, runner }));
}

fn plan_for(percent: i64) -> ActionPlan {
    ActionPlan {
        action: ACTION.into(),
        summary: format!("Set brightness to {percent}%"),
        details: vec![],
        needs_undo: false,
        approve_label: None,
    }
}

fn percent_of(plan: &ActionPlan) -> Result<&str, ToolError> {
    plan.summary
        .rsplit(' ')
        .next()
        .map(|s| s.trim_end_matches('%'))
        .ok_or_else(|| ToolError::Failed("I lost track of the brightness".into()))
}

async fn apply_percent(
    platform: Platform,
    runner: &Arc<dyn CommandRunner>,
    plan: &ActionPlan,
) -> Result<Outcome, ToolError> {
    let p: u32 = percent_of(plan)?
        .parse()
        .map_err(|_| ToolError::Failed("I lost track of the brightness".into()))?;
    run_argv(runner, platform.brightness_set(p))
        .await
        .map_err(|e| tool_error(platform, e, None))?;
    Ok(Outcome::Done {
        message: plan.summary.clone(),
        result: None,
    })
}

struct SetBrightness {
    platform: Platform,
    runner: Arc<dyn CommandRunner>,
}

#[async_trait]
impl Tool for SetBrightness {
    fn name(&self) -> &'static str {
        "display.set_brightness"
    }
    fn action(&self) -> &'static str {
        ACTION
    }
    fn description(&self) -> &'static str {
        "Set the screen brightness to a percentage."
    }
    fn schema(&self) -> Value {
        json!({"type":"object","properties":{"percent":{"type":"integer","minimum":0,"maximum":100}},"required":["percent"]})
    }
    async fn plan(&self, args: &Value) -> Result<ActionPlan, ToolError> {
        let p = int_arg(args, "percent", "how bright you want the screen")?;
        Ok(plan_for(p.clamp(MIN_BRIGHTNESS, 100)))
    }
    async fn apply(&self, plan: &ActionPlan, _args: &Value) -> Result<Outcome, ToolError> {
        apply_percent(self.platform, &self.runner, plan).await
    }
}

struct AdjustBrightness {
    platform: Platform,
    runner: Arc<dyn CommandRunner>,
}

#[async_trait]
impl Tool for AdjustBrightness {
    fn name(&self) -> &'static str {
        "display.adjust_brightness"
    }
    fn action(&self) -> &'static str {
        ACTION
    }
    fn description(&self) -> &'static str {
        "Make the screen brighter or dimmer by a number of percentage points."
    }
    fn schema(&self) -> Value {
        json!({"type":"object","properties":{"delta":{"type":"integer","minimum":-100,"maximum":100}},"required":["delta"]})
    }
    async fn plan(&self, args: &Value) -> Result<ActionPlan, ToolError> {
        let delta = int_arg(
            args,
            "delta",
            "how much brighter or dimmer you want the screen",
        )?;
        let out = run_argv(&self.runner, self.platform.brightness_get())
            .await
            .map_err(|e| {
                tool_error(
                    self.platform,
                    e,
                    Some("I couldn't read the current brightness."),
                )
            })?;
        let current: i64 = self
            .platform
            .parse_brightness(&out)
            .map(i64::from)
            .ok_or_else(|| ToolError::Failed("I couldn't read the current brightness.".into()))?;
        Ok(plan_for(
            (current + delta.clamp(-100, 100)).clamp(MIN_BRIGHTNESS, 100),
        ))
    }
    async fn apply(&self, plan: &ActionPlan, _args: &Value) -> Result<Outcome, ToolError> {
        apply_percent(self.platform, &self.runner, plan).await
    }
}

// ------------------------------------------------------------ text size

/// Its own action name so undo remembers the text size, not the brightness.
pub const TEXT_ACTION: &str = "display.text_scale";
const MIN_TEXT_SCALE: f64 = 1.0;
const MAX_TEXT_SCALE: f64 = 2.0;
const TEXT_SCALE_STEP: f64 = 0.1;

const BIGGER: &str = "Text is bigger.";
const SMALLER: &str = "Text is smaller.";
const AT_MAX: &str = "Text is already as big as it goes.";
const AT_MIN: &str = "Text is already as small as it goes.";

/// One step from `current`, kept to tenths and within the allowed range.
fn stepped(current: f64, bigger: bool) -> f64 {
    let next = if bigger {
        current + TEXT_SCALE_STEP
    } else {
        current - TEXT_SCALE_STEP
    };
    ((next * 10.0).round() / 10.0).clamp(MIN_TEXT_SCALE, MAX_TEXT_SCALE)
}

struct AdjustTextScale {
    platform: Platform,
    runner: Arc<dyn CommandRunner>,
}

#[async_trait]
impl Tool for AdjustTextScale {
    fn name(&self) -> &'static str {
        "display.adjust_text_scale"
    }
    fn action(&self) -> &'static str {
        TEXT_ACTION
    }
    fn description(&self) -> &'static str {
        "Make the text on screen a little bigger or smaller."
    }
    fn schema(&self) -> Value {
        json!({"type":"object","properties":{"direction":{"type":"string","enum":["bigger","smaller"]}},"required":["direction"]})
    }
    async fn plan(&self, args: &Value) -> Result<ActionPlan, ToolError> {
        let bigger = match args.get("direction").and_then(Value::as_str) {
            Some("bigger") => true,
            Some("smaller") => false,
            _ => {
                return Err(ToolError::BadArgs(
                    "I need to know whether you want the text bigger or smaller.".into(),
                ));
            }
        };
        let out = run_argv(&self.runner, self.platform.text_scale_get())
            .await
            .map_err(|e| {
                tool_error(
                    self.platform,
                    e,
                    Some("I couldn't read the current text size."),
                )
            })?;
        let current = self
            .platform
            .parse_text_scale(&out)
            .ok_or_else(|| ToolError::Failed("I couldn't read the current text size.".into()))?;
        let current = current.clamp(MIN_TEXT_SCALE, MAX_TEXT_SCALE);
        let next = stepped(current, bigger);
        let unchanged = (next - current).abs() < 1e-9;
        let summary = match (unchanged, bigger) {
            (true, true) => AT_MAX,
            (true, false) => AT_MIN,
            (false, true) => BIGGER,
            (false, false) => SMALLER,
        };
        // The new value rides in the details; the summary is what the person reads.
        let details = if unchanged {
            vec![]
        } else {
            vec![format!("{next:.1}")]
        };
        Ok(ActionPlan {
            action: TEXT_ACTION.into(),
            summary: summary.into(),
            details,
            needs_undo: false,
            approve_label: None,
        })
    }
    async fn apply(&self, plan: &ActionPlan, _args: &Value) -> Result<Outcome, ToolError> {
        // Already at the edge: nothing to change.
        let Some(value) = plan.details.first() else {
            return Ok(Outcome::Done {
                message: plan.summary.clone(),
                result: None,
            });
        };
        let factor: f64 = value
            .parse()
            .ok()
            .filter(|f| (MIN_TEXT_SCALE..=MAX_TEXT_SCALE).contains(f))
            .ok_or_else(|| ToolError::Failed("I lost track of the text size".into()))?;
        run_argv(&self.runner, self.platform.text_scale_set(factor))
            .await
            .map_err(|e| tool_error(self.platform, e, None))?;
        Ok(Outcome::Done {
            message: plan.summary.clone(),
            result: None,
        })
    }
}
