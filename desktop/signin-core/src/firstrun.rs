//! First-run state (R18). Phases: Steps, Tour, Done. Holds no secret: the key lives in agentd.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FirstRunStep {
    Where,
    Key,
    /// Information only: no choice, no state.
    Model,
    Privacy,
    BringOver,
}

const ORDER: [FirstRunStep; 5] = [
    FirstRunStep::Where,
    FirstRunStep::Key,
    FirstRunStep::Model,
    FirstRunStep::Privacy,
    FirstRunStep::BringOver,
];

fn pos(s: FirstRunStep) -> usize {
    ORDER.iter().position(|x| *x == s).unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FirstRunPhase {
    Steps,
    Tour,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AiPlaces {
    DeviceOnly,
    DeviceAndCloud,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirstRunState {
    pub version: u32,
    pub phase: FirstRunPhase,
    pub step: FirstRunStep,
    pub places: Option<AiPlaces>,
    pub key_saved: bool,
    pub cap_usd: Option<u32>,
    pub location_for_weather: Option<bool>,
    pub skipped: Vec<FirstRunStep>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Availability {
    pub importer: bool,
}

pub fn steps(a: &Availability, places: Option<AiPlaces>) -> Vec<FirstRunStep> {
    ORDER
        .into_iter()
        .filter(|s| match s {
            FirstRunStep::Key => places != Some(AiPlaces::DeviceOnly),
            FirstRunStep::BringOver => a.importer,
            _ => true,
        })
        .collect()
}

impl FirstRunState {
    pub fn fresh() -> Self {
        Self {
            version: 1,
            phase: FirstRunPhase::Steps,
            step: FirstRunStep::Where,
            places: None,
            key_saved: false,
            cap_usd: None,
            location_for_weather: None,
            skipped: Vec::new(),
        }
    }

    fn record_skipped(&mut self, s: FirstRunStep) {
        if !self.skipped.contains(&s) {
            self.skipped.push(s);
        }
    }

    fn advance(&mut self, a: &Availability) {
        if self.phase != FirstRunPhase::Steps {
            return;
        }
        if self.step == FirstRunStep::Where && self.places == Some(AiPlaces::DeviceOnly) {
            self.record_skipped(FirstRunStep::Key);
        }
        let here = pos(self.step);
        match steps(a, self.places).into_iter().find(|s| pos(*s) > here) {
            Some(n) => self.step = n,
            None => self.phase = FirstRunPhase::Tour,
        }
    }

    pub fn next(&mut self, a: &Availability) {
        self.advance(a);
    }

    pub fn skip(&mut self, a: &Availability) {
        if self.phase != FirstRunPhase::Steps {
            return;
        }
        self.record_skipped(self.step);
        self.advance(a);
    }

    pub fn back(&mut self, a: &Availability) {
        if self.phase != FirstRunPhase::Steps {
            return;
        }
        let here = pos(self.step);
        if let Some(p) = steps(a, self.places)
            .into_iter()
            .rev()
            .find(|s| pos(*s) < here)
        {
            self.step = p;
        }
    }

    /// The only thing that sets `Done`.
    pub fn tour_done(&mut self) {
        self.phase = FirstRunPhase::Done;
    }

    pub fn overlay_wanted(&self) -> bool {
        self.phase == FirstRunPhase::Steps
    }

    pub fn tour_wanted(&self) -> bool {
        self.phase == FirstRunPhase::Tour
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Corrupt input restarts in `Steps`; a newer file version is `Done` (never re-run).
    pub fn load(s: &str) -> Self {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(s) else {
            return Self::fresh();
        };
        if v.get("version")
            .and_then(|x| x.as_u64())
            .is_some_and(|n| n > 1)
        {
            return Self {
                phase: FirstRunPhase::Done,
                ..Self::fresh()
            };
        }
        serde_json::from_value(v).unwrap_or_else(|_| Self::fresh())
    }
}
