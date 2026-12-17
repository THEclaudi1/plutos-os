//! Zip files: what is in one, and taking its files out in the background.
//!
//! Only the outside of it: the code comes with the next commit, and the tests
//! fail until then.
#![allow(dead_code, unused_imports)]

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gtk4::gio::{self, prelude::*};
use gtk4::glib;
use pikko_app_bridge::roots::Roots;
use pikko_app_bridge::{ExtractReply, FilesDone, JobEnd, JobState, JobView, JobsView, ZipView};
use pikko_apps_core::files::{UndoStack, UndoStep};
use pikko_apps_core::zips::{self, Disk, LocalTime, Plan};

use super::{Files, NOT_A_FOLDER, Via, check, path_of, resolve};
use crate::backend::{AppCtx, TokenTarget};
use crate::window::WindowHandle;

pub const ZIP: &str = "application/zip";
const TICK: Duration = Duration::from_millis(200);
const MAX_WAITING: usize = 20;
const STOPPED: &str = "Stopped. Nothing was extracted.";
const DRIVE_GONE: &str = "The drive was removed, so nothing was extracted.";
const FULL_LINE: &str = "A lot of zips are waiting already. Try again when some are done.";
const NOT_YET: &str = "Not yet.";

pub async fn is_zip(_file: &Path) -> bool {
    false
}

struct Source;

impl Source {
    fn of(_ctx: &AppCtx, _token: &str) -> Result<Source, String> {
        Err(NOT_YET.to_owned())
    }
}

pub fn outside(_raw: &Path) -> Option<PathBuf> {
    None
}

pub fn landing(roots: &Roots) -> (PathBuf, &'static str) {
    (roots.home.clone(), "")
}

async fn read_list(_zip: &Source, _stop: Arc<AtomicBool>) -> Result<(Plan, u64), String> {
    Err(NOT_YET.to_owned())
}

pub async fn look(_files: &Files, _ctx: &AppCtx, _token: &str) -> Result<ZipView, String> {
    Err(NOT_YET.to_owned())
}

pub enum To {
    Beside,
    Picked,
}

pub async fn extract(
    _files: &Files,
    _ctx: &AppCtx,
    _token: &str,
    _to: To,
    _anyway: bool,
) -> Result<ExtractReply, String> {
    Err(NOT_YET.to_owned())
}

fn picked(_ctx: &AppCtx, _folder: &Path) -> Result<PathBuf, String> {
    Err(NOT_YET.to_owned())
}

#[derive(Default)]
struct Far {
    bytes: AtomicU64,
}

struct Job {
    far: Arc<Far>,
}

pub struct Jobs {
    parts: Parts,
    line: RefCell<VecDeque<Job>>,
    tell: Box<dyn Fn(&WindowHandle)>,
    notify: Box<dyn Fn(String)>,
    #[cfg(test)]
    gate: Arc<Mutex<()>>,
}

impl Jobs {
    pub fn new(_undo: Rc<RefCell<UndoStack>>, file: PathBuf) -> Jobs {
        Jobs {
            parts: Parts { file },
            line: RefCell::default(),
            tell: Box::new(|_| {}),
            notify: Box::new(|_| {}),
            #[cfg(test)]
            gate: Arc::default(),
        }
    }

    pub fn file() -> PathBuf {
        PathBuf::new()
    }

    pub fn tidy(&self) {}

    fn new_look(&self, _win_id: u32) -> Arc<AtomicBool> {
        Arc::default()
    }

    pub fn stop_look(&self, _win_id: u32) {}

    pub fn view(&self, _ctx: &AppCtx) -> JobsView {
        JobsView::default()
    }

    pub fn cancel(&self, _id: u32) {}
}

pub async fn undo(_files: &Files, _ctx: &AppCtx, _id: u32) -> Result<FilesDone, String> {
    Err(NOT_YET.to_owned())
}

struct Place {
    zone: glib::TimeZone,
}

impl Disk for Place {
    fn free(&self, _at: &Path) -> Option<u64> {
        None
    }

    fn rename(&self, _from: &Path, _to: &Path) -> io::Result<()> {
        Ok(())
    }

    fn local_time(&self, _t: LocalTime) -> Option<i64> {
        None
    }
}

struct Parts {
    file: PathBuf,
}

fn read_parts(file: &Path) -> Vec<String> {
    let text = fs::read(file).unwrap_or_default();
    serde_json::from_slice(&text).unwrap_or_default()
}

fn part_at(_uri: &str) -> Option<PathBuf> {
    None
}

impl Parts {
    fn add(&self, _part: &Path) {}

    fn clean(&self, _left: &[String]) {}
}

#[cfg(test)]
mod tests;
