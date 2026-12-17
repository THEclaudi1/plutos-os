//! Clock's backend, so far only the top of its window.

use async_trait::async_trait;
use pikko_app_bridge::{AppCall, AppId};
use serde_json::Value;

use crate::backend::{AppBackend, AppCtx, NoCalls};

pub struct Clock;

#[async_trait(?Send)]
impl AppBackend for Clock {
    fn app(&self) -> AppId {
        AppId::Clock
    }

    async fn handle(&self, call: AppCall, ctx: &AppCtx) -> Result<Value, String> {
        NoCalls(AppId::Clock, None).handle(call, ctx).await
    }

    fn top_tabs(&self) -> Option<&'static [&'static str]> {
        Some(&["Alarms", "Stopwatch", "World clock"])
    }
}
