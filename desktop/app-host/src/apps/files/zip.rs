//! Zip files: what is in one, and taking its files out or making a new one in
//! the background.
//!
//! What may come out of a zip is decided in `pikko_apps_core::zips`. Here is
//! the part that needs Files: which file a token means and where the result
//! goes, one job at a time on a worker thread, how far it is, its undo step,
//! and a list of the folders and zips that aren't whole yet, so that what a
//! crash leaves behind is removed at the next start. What is only for making
//! a zip is in `compress`.
//!
//! Opening a zip only shows it, whoever opens it. Files are taken out when
//! the page asks for it, and the page asks when a person double-clicks the
//! zip, presses Enter or presses a button.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures_util::future::{Either, select};
use gtk4::gio::{self, prelude::*};
use gtk4::glib;
use pikko_app_bridge::roots::Roots;
use pikko_app_bridge::{ExtractReply, FilesDone, JobEnd, JobState, JobView, JobsView, ZipView};
use pikko_apps_common::notify::banner;
use pikko_apps_core::files::{UNDO_CAPACITY, UndoStack, UndoStep, display_name, follow};
use pikko_apps_core::zips::{self, Disk, LocalTime, PART, Plan, Progress, ZipError};
use rustix::fs::{CWD, Mode, OFlags, RenameFlags};
use rustix::io::Errno;
use uuid::Uuid;

use super::drives::Hub;
use super::ops::{self, entry_at, exists, io_words};
use super::{Files, NOT_A_FOLDER, Via, check, list, path_of, resolve};
use crate::apps::calculator::{state_file, write_private};
use crate::apps::viewer::REFUSED;
use crate::backend::{AppCtx, TokenTarget};
use crate::pick::pick_folder;
use crate::window::WindowHandle;

mod compress;
pub use compress::compress;

/// What the system calls a zip. Word files, e-books and the like are zips
/// inside too, but have names of their own.
pub const ZIP: &str = "application/zip";

pub async fn is_zip(file: &Path) -> bool {
    ops::content_type(file).await.as_deref() == Some(ZIP)
}

/// How many names the side panel shows.
const NAMES: usize = 7;
/// How often the page hears how far a job is. One that is over sooner shows
/// only its result.
const TICK: Duration = Duration::from_millis(200);
/// How many zips may wait for their turn.
const MAX_WAITING: usize = 20;
/// How many things that aren't whole are remembered.
const MAX_PARTS: usize = 50;
/// The list of them is ours and short: a larger file isn't read.
const MAX_LIST_BYTES: u64 = 256 * 1024;

const STOPPED: &str = "Stopped. Nothing was extracted.";
const DRIVE_GONE: &str = "The drive was removed, so nothing was extracted.";
const FULL_LINE: &str = "A lot of zips are waiting already. Try again when some are done.";

fn words(e: &ZipError) -> String {
    match e {
        ZipError::Stopped => STOPPED.to_owned(),
        ZipError::Io(e) => match e.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => {
                "There wasn't enough room, so nothing was extracted.".to_owned()
            }
            io::ErrorKind::FileTooLarge => {
                "That disk can't hold a file this big, so nothing was extracted.".to_owned()
            }
            io::ErrorKind::NotFound => {
                "The zip or its folder isn't there any more, so nothing was extracted.".to_owned()
            }
            _ => io_words(e),
        },
        e => e.words().unwrap_or_default(),
    }
}

/// What a worker thread that ended badly counts as.
fn broken<T>(_: T) -> ZipError {
    ZipError::Io(io::Error::other("the worker thread stopped"))
}

// ------------------------------------------------------------- which zip

/// A zip, and where its files go when nobody says otherwise.
struct Source {
    file: PathBuf,
    /// Its name, as text to show.
    name: String,
    into: PathBuf,
}

impl Source {
    fn of(ctx: &AppCtx, token: &str) -> Result<Source, String> {
        let (file, item, into) = match resolve(ctx, token, Via::Target) {
            Ok(file) => {
                // What is in a link to a zip goes beside the link, under its
                // name.
                let item = resolve(ctx, token, Via::Item).unwrap_or_else(|_| file.clone());
                let beside = item.parent().unwrap_or(&ctx.roots.home).to_path_buf();
                (file, item, beside)
            }
            // Not in home or on a drive. Only what the person opened this
            // window with is read then: no page can name such a file.
            Err(why) => {
                let target = ctx.tokens.borrow().get(token).cloned();
                let item = target
                    .filter(|t| ctx.launch.contains(t))
                    .and_then(|t| path_of(&t))
                    .ok_or_else(|| why.clone())?;
                let file = outside(&item).ok_or(why)?;
                (file, item, landing(&ctx.roots).0)
            }
        };
        let name = item.file_name().map(display_name).unwrap_or_default();
        Ok(Source { file, name, into })
    }
}

/// The file `raw` leads to, in a place Files can't show; none for what isn't
/// a person's file at all.
pub fn outside(raw: &Path) -> Option<PathBuf> {
    let file = fs::canonicalize(raw).ok()?;
    let refused = REFUSED.iter().any(|p| file.starts_with(p));
    (!refused && file.is_file()).then_some(file)
}

/// Where the files of such a zip go, and what that place is called.
pub fn landing(roots: &Roots) -> (PathBuf, &'static str) {
    match list::special(roots, glib::UserDirectory::Downloads) {
        Some(dir) => (dir, "Downloads"),
        None => (roots.home.clone(), "Home"),
    }
}

/// The zip, open for reading. A pipe that was put in its place doesn't hang
/// anything, and is refused.
fn open(file: &Path) -> io::Result<File> {
    let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let file = File::from(rustix::fs::open(file, flags, Mode::empty())?);
    if file.metadata()?.is_file() {
        Ok(file)
    } else {
        Err(io::ErrorKind::InvalidInput.into())
    }
}

// ------------------------------------------------------------ what is inside

/// Reads the zip's list on a worker thread, and how big the zip is. Nothing
/// is taken out.
async fn read_list(zip: &Source, stop: Arc<AtomicBool>) -> Result<(Plan, u64), String> {
    let (file, name) = (zip.file.clone(), zip.name.clone());
    gio::spawn_blocking(move || {
        let mut zip = open(&file).map_err(ZipError::Io)?;
        let bytes = zip.metadata().map_err(ZipError::Io)?.len();
        let plan = zips::look(&mut zip, zips::stem(&name), &|| !stop.load(Relaxed))?;
        Ok((plan, bytes))
    })
    .await
    .unwrap_or_else(|e| Err(broken(e)))
    .map_err(|e| words(&e))
}

/// What the side panel shows. A window looks at one zip at a time: a new
/// look ends the one before.
pub async fn look(files: &Files, ctx: &AppCtx, token: &str) -> Result<ZipView, String> {
    let zip = Source::of(ctx, token)?;
    let (plan, _) = read_list(&zip, files.jobs.new_look(ctx.win_id)).await?;
    Ok(ZipView {
        files: plan.files(),
        folders: plan.folders(),
        size: plan.size(),
        names: plan.first_names(NAMES),
    })
}

// ----------------------------------------------------------------- the jobs

/// Where the files go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum To {
    /// Beside the zip, or in Downloads for one in a place Files can't show.
    Beside,
    /// The folder the person picks in the system's dialog.
    Picked,
}

/// Starts taking the files out, or says why not, or what to ask first.
pub async fn extract(
    files: &Files,
    ctx: &AppCtx,
    token: &str,
    to: To,
    anyway: bool,
) -> Result<ExtractReply, String> {
    let zip = Source::of(ctx, token)?;
    let (plan, bytes) = read_list(&zip, Arc::default()).await?;
    let ask = plan
        .question(bytes)
        .filter(|_| !anyway)
        .map(|message| ExtractReply::Ask { message });
    let into = match (to, &ask) {
        (To::Beside, _) => zip.into,
        // Asked first, so that nobody picks a folder twice.
        (To::Picked, Some(ask)) => return Ok(ask.clone()),
        (To::Picked, None) => match pick_folder().await {
            Some(folder) => picked(ctx, &folder)?,
            None => return Ok(ExtractReply::Cancelled),
        },
    };
    let task = Task {
        own_disk: !on_drive(ctx, &into),
        on_drive: on_drive(ctx, &zip.file) || on_drive(ctx, &into),
        home: into == ctx.roots.home,
        title: format!("Extracting {}", zip.name),
        name: zip.name,
        work: Work::Extract(zip.file),
        into,
    };
    plan.fits(free(&task.into), task.own_disk)
        .map_err(|e| words(&e))?;
    if let Some(ask) = ask {
        return Ok(ask);
    }
    let far = Far::default();
    far.holds(plan.files(), plan.size());
    files.jobs.add(files.hub(ctx), ctx, task, far)?;
    Ok(ExtractReply::Started)
}

fn on_drive(ctx: &AppCtx, at: &Path) -> bool {
    let drives = ctx.shared.drives.borrow();
    drives.iter().any(|drive| at.starts_with(drive))
}

/// The folder someone picked, if Files can show it.
fn picked(ctx: &AppCtx, folder: &Path) -> Result<PathBuf, String> {
    // A stick may have been plugged in while the dialog was open.
    let roots = ctx.roots.with_drives(ctx.shared.drives.borrow().clone());
    let folder = check(&roots, folder, Via::Target)?;
    if folder.is_dir() {
        Ok(folder)
    } else {
        Err(NOT_A_FOLDER.to_owned())
    }
}

/// What a job does.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Work {
    /// Takes everything out of this zip.
    Extract(PathBuf),
    /// Makes a zip of these.
    Compress(Vec<PathBuf>),
}

impl Work {
    fn words(&self, e: &ZipError) -> String {
        match self {
            Work::Extract(_) => words(e),
            Work::Compress(_) => compress::words(e),
        }
    }

    fn drive_gone(&self) -> &'static str {
        match self {
            Work::Extract(_) => DRIVE_GONE,
            Work::Compress(_) => compress::DRIVE_GONE,
        }
    }

    /// What it reads.
    fn needs(&self) -> &[PathBuf] {
        match self {
            Work::Extract(zip) => std::slice::from_ref(zip),
            Work::Compress(items) => items,
        }
    }
}

/// What a worker thread has to do.
#[derive(Debug, Clone)]
struct Task {
    work: Work,
    /// What the line at the bottom calls it.
    title: String,
    /// The zip's name, as text to show.
    name: String,
    /// The folder the result goes to.
    into: PathBuf,
    /// `into` is on the computer's own disk.
    own_disk: bool,
    /// `into` is the home folder itself.
    home: bool,
    /// What it reads or `into` is on a drive that can be pulled out.
    on_drive: bool,
}

/// What the worker thread and the window share: how far the job is, and
/// whether it has to stop.
#[derive(Debug, Default)]
struct Far {
    stop: AtomicBool,
    files: AtomicU32,
    bytes: AtomicU64,
    /// How much there is: of no files, as long as they are being counted.
    of: AtomicU32,
    size: AtomicU64,
}

impl Far {
    fn holds(&self, files: u32, size: u64) {
        self.size.store(size, Relaxed);
        self.of.store(files, Relaxed);
    }
}

/// A job that runs or waits.
struct Job {
    id: u32,
    /// The window that shows it: the last one that asked for it.
    win_id: u32,
    window: WindowHandle,
    task: Task,
    far: Arc<Far>,
}

impl Job {
    fn view(&self, first: bool) -> JobView {
        let (files, of) = (self.far.files.load(Relaxed), self.far.of.load(Relaxed));
        let (done, all) = match self.far.size.load(Relaxed) {
            0 => (u64::from(files), u64::from(of)),
            size => (self.far.bytes.load(Relaxed), size),
        };
        let percent = u128::from(done) * 100 / u128::from(all.max(1));
        JobView {
            job: self.id,
            state: match first {
                _ if self.far.stop.load(Relaxed) => JobState::Stopping,
                true => JobState::Running,
                false => JobState::Waiting,
            },
            title: self.task.title.clone(),
            files: files.min(of),
            of,
            percent: percent.min(100) as u32,
        }
    }
}

/// A job that is over, until its window asks.
struct Ended {
    win_id: u32,
    job: u32,
    message: String,
    made: Option<PathBuf>,
    /// A new zip gets its real name from the person.
    rename: bool,
}

impl Ended {
    fn view(self, ctx: &AppCtx) -> JobEnd {
        let made = self.made.filter(|m| exists(m));
        let place = made.as_deref().and_then(Path::parent).map(|dir| {
            // The same token as the folder's own listing has.
            let target = if dir == ctx.roots.home {
                TokenTarget::Place("home".into())
            } else {
                TokenTarget::Path(dir.to_path_buf())
            };
            ctx.tokens.borrow_mut().issue(target)
        });
        JobEnd {
            job: self.job,
            message: self.message,
            undoable: made.is_some(),
            rename: self.rename && made.is_some(),
            made: made.map(|m| entry_at(&ctx.tokens, &m)),
            place,
        }
    }
}

/// The jobs of this process, whichever window they are for.
pub struct Jobs {
    undo: Rc<RefCell<UndoStack>>,
    parts: Arc<Parts>,
    /// What the last run left behind, until it is being removed.
    left: RefCell<Vec<String>>,
    last_id: Cell<u32>,
    /// In their order. The first one runs.
    line: RefCell<VecDeque<Job>>,
    ended: RefCell<Vec<Ended>>,
    /// What each job made and where that is now, the newest first: a
    /// message's Undo takes back its own job.
    made: RefCell<VecDeque<(u32, PathBuf)>>,
    /// Each window's look at a zip. True ends it.
    looks: RefCell<HashMap<u32, Arc<AtomicBool>>>,
    /// Tells a window's page that its jobs changed. The page then asks.
    tell: Box<dyn Fn(&WindowHandle)>,
    /// Says it in a notification, for someone who has no page to see.
    notify: Box<dyn Fn(String)>,
    /// Tests hold the worker thread here.
    #[cfg(test)]
    gate: Arc<Mutex<()>>,
}

/// Keeps the app running, also when its last window closes.
fn stay() -> Option<gio::ApplicationHoldGuard> {
    gio::Application::default().map(|app| app.hold())
}

impl Jobs {
    /// `file`: where the list of what isn't whole is kept.
    pub fn new(undo: Rc<RefCell<UndoStack>>, file: PathBuf) -> Jobs {
        let left = read_parts(&file);
        Jobs {
            undo,
            parts: Arc::new(Parts {
                file,
                uris: Mutex::new(left.clone()),
            }),
            left: RefCell::new(left),
            last_id: Cell::new(0),
            line: RefCell::default(),
            ended: RefCell::default(),
            made: RefCell::default(),
            looks: RefCell::default(),
            tell: Box::new(|window| window.emit(r#"{"event":"files_jobs","data":null}"#)),
            notify: Box::new(|text| {
                let stay = stay();
                glib::spawn_future_local(async move {
                    let _ = banner("Files", &text).await;
                    drop(stay);
                });
            }),
            #[cfg(test)]
            gate: Arc::default(),
        }
    }

    /// Where Files keeps that list.
    pub fn file() -> PathBuf {
        let xdg = std::env::var("XDG_STATE_HOME").ok();
        state_file(xdg.as_deref(), &glib::home_dir()).with_file_name("files-jobs.json")
    }

    /// Removes what the last run left behind, once.
    pub fn tidy(&self) {
        let left = self.left.take();
        if !left.is_empty() {
            let parts = self.parts.clone();
            drop(gio::spawn_blocking(move || parts.clean(&left)));
        }
    }

    /// The window `win_id` looks at another zip.
    fn new_look(&self, win_id: u32) -> Arc<AtomicBool> {
        self.stop_look(win_id);
        let stop = Arc::<AtomicBool>::default();
        self.looks.borrow_mut().insert(win_id, stop.clone());
        stop
    }

    pub fn stop_look(&self, win_id: u32) {
        if let Some(stop) = self.looks.borrow_mut().remove(&win_id) {
            stop.store(true, Relaxed);
        }
    }

    fn add(
        self: &Rc<Self>,
        hub: &Rc<Hub>,
        ctx: &AppCtx,
        task: Task,
        far: Far,
    ) -> Result<(), String> {
        let mut line = self.line.borrow_mut();
        // A second double-click while the first is still at work.
        let same = line.iter().position(|j| {
            j.task.work == task.work && j.task.into == task.into && !j.far.stop.load(Relaxed)
        });
        if let Some(at) = same {
            let job = &mut line[at];
            job.win_id = ctx.win_id;
            let before = std::mem::replace(&mut job.window, ctx.window.clone());
            drop(line);
            (self.tell)(&before);
        } else if line.len() > MAX_WAITING {
            return Err(FULL_LINE.to_owned());
        } else {
            let id = self.last_id.get().wrapping_add(1);
            self.last_id.set(id);
            line.push_back(Job {
                id,
                win_id: ctx.win_id,
                window: ctx.window.clone(),
                task,
                far: Arc::new(far),
            });
            if line.len() == 1 {
                // It tells the page itself, when it takes a while. Its window
                // can close before it gets to its first step.
                glib::spawn_future_local(self.clone().run(hub.clone(), stay()));
                return Ok(());
            }
            drop(line);
        }
        (self.tell)(&ctx.window);
        Ok(())
    }

    /// One job after the other, until there are none.
    async fn run(self: Rc<Self>, hub: Rc<Hub>, _stay: Option<gio::ApplicationHoldGuard>) {
        // No drive is ejected meanwhile.
        let _busy = hub.begin();
        loop {
            let first = self
                .line
                .borrow()
                .front()
                .map(|j| (j.task.clone(), j.far.clone()));
            let Some((task, far)) = first else {
                return;
            };
            let outcome = match self.worked(task.clone(), far).await {
                Ok(done) => Ok(done),
                Err(e) => {
                    use ZipError::{Changed, Io, Unreadable};
                    let gone = matches!(e, Io(_) | Unreadable { .. } | Changed { .. })
                        && pulled_out(&hub, &task).await;
                    Err(match gone {
                        true => task.work.drive_gone().to_owned(),
                        false => task.work.words(&e),
                    })
                }
            };
            let job = self.line.borrow_mut().pop_front();
            if let Some(job) = job {
                self.end(job, outcome);
            }
        }
    }

    /// The first job, on a worker thread. Its window hears how far it is.
    async fn worked(&self, task: Task, far: Arc<Far>) -> Result<Done, ZipError> {
        let parts = self.parts.clone();
        let on_thread = far.clone();
        #[cfg(test)]
        let gate = self.gate.clone();
        let mut at_work = gio::spawn_blocking(move || {
            #[cfg(test)]
            drop(gate.lock());
            work(&task, &on_thread, &parts)
        });
        let mut told = None;
        loop {
            match select(at_work, glib::timeout_future(TICK)).await {
                Either::Left((done, _)) => return done.unwrap_or_else(|e| Err(broken(e))),
                Either::Right((_, rest)) => at_work = rest,
            }
            let now = [&far.files, &far.of].map(|n| n.load(Relaxed));
            let now = Some((now, far.bytes.load(Relaxed)));
            if told != now {
                told = now;
                let window = self.line.borrow().front().map(|j| j.window.clone());
                if let Some(window) = window {
                    (self.tell)(&window);
                }
            }
        }
    }

    fn end(&self, job: Job, outcome: Result<Done, String>) {
        let (message, made) = match outcome {
            Ok(Done { made, left_out }) => {
                let name = made.file_name().map(display_name).unwrap_or_default();
                let left_out = left_out.map(|l| format!(" {l}")).unwrap_or_default();
                (format!("{name} is ready.{left_out}"), Some(made))
            }
            Err(words) => (words, None),
        };
        if !job.window.has_page() {
            (self.notify)(match made {
                Some(_) => message.clone(),
                None => format!("{}: {message}", job.task.name),
            });
        }
        if let Some(made) = &made {
            self.undo.borrow_mut().push(UndoStep::TrashCopies {
                paths: vec![made.clone()],
            });
            let mut all = self.made.borrow_mut();
            all.push_front((job.id, made.clone()));
            all.truncate(UNDO_CAPACITY);
        }
        self.ended.borrow_mut().push(Ended {
            win_id: job.win_id,
            job: job.id,
            message,
            made,
            rename: matches!(job.task.work, Work::Compress(_)),
        });
        (self.tell)(&job.window);
    }

    /// The jobs of the window that asks, and those of windows that are
    /// closed: from now on they are this one's. A result is given once.
    pub fn view(&self, ctx: &AppCtx) -> JobsView {
        let mut line = self.line.borrow_mut();
        for job in line.iter_mut().filter(|j| !j.window.is_open()) {
            job.win_id = ctx.win_id;
            job.window = ctx.window.clone();
        }
        let jobs = line
            .iter()
            .enumerate()
            .filter(|(_, j)| j.win_id == ctx.win_id)
            .map(|(i, j)| j.view(i == 0))
            .collect();
        let ended = self
            .ended
            .borrow_mut()
            .extract_if(.., |e| e.win_id == ctx.win_id)
            .map(|e| e.view(ctx))
            .collect();
        JobsView { jobs, ended }
    }

    /// Stops a job. One that runs says itself when it has stopped.
    pub fn cancel(&self, id: u32) {
        let mut line = self.line.borrow_mut();
        // None: it ended just now.
        let Some(at) = line.iter().position(|j| j.id == id) else {
            return;
        };
        line[at].far.stop.store(true, Relaxed);
        if at == 0 {
            let window = line[at].window.clone();
            drop(line);
            (self.tell)(&window);
        } else if let Some(job) = line.remove(at) {
            drop(line);
            let stopped = job.task.work.words(&ZipError::Stopped);
            self.end(job, Err(stopped));
        }
    }

    /// Something is at `to` now and was at `from`: it was renamed or moved,
    /// or that was taken back. What a job made is found there, also when it
    /// is the folder around it that moved.
    pub fn moved(&self, from: &Path, to: &Path) {
        let mut made = self.made.borrow_mut();
        let mut ended = self.ended.borrow_mut();
        let of_jobs = made.iter_mut().map(|(_, at)| at);
        for at in of_jobs.chain(ended.iter_mut().filter_map(|e| e.made.as_mut())) {
            if let Some(now) = follow(at, from, to) {
                *at = now;
            }
        }
    }
}

/// Takes back what one job made, whatever was done since.
pub async fn undo(files: &Files, ctx: &AppCtx, id: u32) -> Result<FilesDone, String> {
    let made = {
        let mut made = files.jobs.made.borrow_mut();
        let at = made.iter().position(|(job, _)| *job == id);
        at.and_then(|at| made.remove(at)).map(|(_, made)| made)
    };
    let step = made.map(|made| {
        // Its new name is gone with it, so Ctrl+Z has no use for that step.
        files.undo.borrow_mut().forget(&made);
        UndoStep::TrashCopies { paths: vec![made] }
    });
    ops::undo_step(files, ctx, step).await
}

/// Whether a drive the job needs is gone. The news may come a little after
/// the first error.
async fn pulled_out(hub: &Hub, task: &Task) -> bool {
    for _ in 0..5 {
        hub.refresh();
        if hub.is_gone(&task.into) || task.work.needs().iter().any(|at| hub.is_gone(at)) {
            return true;
        }
        if !task.on_drive {
            return false;
        }
        glib::timeout_future(TICK).await;
    }
    false
}

// ------------------------------------------------------ on the worker thread

struct Done {
    made: PathBuf,
    left_out: Option<String>,
}

/// Writes a job's result to where it is until it is whole.
type Write<'a> =
    Box<dyn FnOnce(&Path, &Place, &mut dyn FnMut(Progress) -> bool) -> Result<(), ZipError> + 'a>;

/// All of one job.
fn work(task: &Task, far: &Far, parts: &Parts) -> Result<Done, ZipError> {
    // It may have waited a while: what it reads is looked at now, and the
    // folder has to be where it was.
    let go_on = || !far.stop.load(Relaxed);
    let room = free(&task.into);
    let (name, left_out, write): (String, Option<String>, Write) = match &task.work {
        Work::Extract(file) => {
            let mut zip = open(file).map_err(ZipError::Io)?;
            let plan = zips::look(&mut zip, zips::stem(&task.name), &go_on)?;
            plan.fits(room, task.own_disk)?;
            (
                plan.folder_name().to_owned(),
                plan.left_out(),
                Box::new(move |part, disk, tick| {
                    zips::extract(&mut zip, &plan, part, task.own_disk, disk, tick)
                }),
            )
        }
        Work::Compress(items) => {
            let gone = |_| ZipError::Io(io::ErrorKind::NotFound.into());
            let from = compress::Held::around(items).map_err(gone)?;
            let load = zips::gather(items, &from, &go_on)?;
            load.fits(room, task.own_disk)?;
            far.holds(load.files(), load.size());
            (
                task.name.clone(),
                load.left_out(),
                Box::new(move |part, disk, tick| {
                    zips::compress(load, &from, part, task.own_disk, disk, tick)
                }),
            )
        }
    };
    if fs::canonicalize(&task.into).map_err(ZipError::Io)? != task.into {
        return Err(ZipError::Io(io::ErrorKind::NotFound.into()));
    }

    let id = Uuid::new_v4().simple().to_string();
    let part = task.into.join(zips::part_name(&name, &id));
    parts.add(&part);
    let disk = Place {
        zone: glib::TimeZone::local(),
    };
    let mut tick = |p: Progress| {
        far.files.store(p.files, Relaxed);
        far.bytes.store(p.bytes, Relaxed);
        go_on()
    };
    let done = write(&part, &disk, &mut tick).and_then(|()| {
        let named = name_it(task, &name, &part, &disk, &go_on);
        if named.is_err() {
            remove(&part);
        }
        named
    });
    match &done {
        // The stick may be gone, with a part of the result on it: the next
        // start looks.
        Err(ZipError::Io(_)) if !task.own_disk => {}
        _ => parts.forget(&part),
    }
    done.map(|made| Done { made, left_out })
}

/// Gives what is whole its name.
fn name_it(
    task: &Task,
    name: &str,
    part: &Path,
    disk: &Place,
    go_on: &dyn Fn() -> bool,
) -> Result<PathBuf, ZipError> {
    if task.own_disk {
        // Or a power cut could leave a folder that looks whole and is full of
        // empty files. (A stick is written out when it is ejected.)
        let whole = File::open(part).map_err(ZipError::Io)?;
        let written = or_stop(move || rustix::fs::syncfs(whole), go_on)?;
        written.map_err(|e| ZipError::Io(e.into()))?;
    }
    if !go_on() {
        return Err(ZipError::Stopped);
    }
    let folder = matches!(task.work, Work::Extract(_));
    // Ubuntu runs programs from a folder called bin in the home folder.
    let taken = |name: &str| task.home && name == "bin";
    zips::finish(part, name, folder, disk, &taken).map_err(ZipError::Io)
}

/// Takes away a folder or a zip that isn't whole, and nothing else that may
/// be there now.
fn remove(part: &Path) {
    let _ = match fs::symlink_metadata(part) {
        Ok(it) if it.is_dir() => fs::remove_dir_all(part),
        Ok(it) if it.is_file() => fs::remove_file(part),
        _ => Ok(()),
    };
}

/// What `slow` gives, or `Stopped` as soon as `go_on` says no: a slow disk can
/// take many seconds to write everything out, and nobody who said Cancel waits
/// for that.
fn or_stop<T: Send + 'static>(
    slow: impl FnOnce() -> T + Send + 'static,
    go_on: &dyn Fn() -> bool,
) -> Result<T, ZipError> {
    let slow = std::thread::spawn(slow);
    while !slow.is_finished() {
        if !go_on() {
            return Err(ZipError::Stopped);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    slow.join().map_err(broken)
}

fn free(at: &Path) -> Option<u64> {
    let disk = rustix::fs::statvfs(at).ok()?;
    // A network folder that can't say has no blocks at all.
    (disk.f_blocks > 0).then(|| disk.f_bavail.saturating_mul(disk.f_frsize))
}

/// The disk the new folder goes to.
struct Place {
    zone: glib::TimeZone,
}

impl Disk for Place {
    fn free(&self, at: &Path) -> Option<u64> {
        free(at)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        match rustix::fs::renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
            // Network folders can't be told not to replace. What gets its
            // name here is a folder, and a folder takes the place of nothing
            // but an empty one.
            Err(Errno::INVAL | Errno::NOSYS | Errno::OPNOTSUPP) if from.is_dir() => {
                if exists(to) {
                    return Err(io::ErrorKind::AlreadyExists.into());
                }
                fs::rename(from, to)
            }
            done => Ok(done?),
        }
    }

    fn local_time(&self, t: LocalTime) -> Option<i64> {
        glib::DateTime::new(
            &self.zone,
            t.year.into(),
            t.month.into(),
            t.day.into(),
            t.hour.into(),
            t.minute.into(),
            t.second.into(),
        )
        .ok()
        .map(|d| d.to_unix())
    }

    fn clock(&self, unix: i64) -> Option<LocalTime> {
        let t = glib::DateTime::from_unix_utc(unix)
            .and_then(|t| t.to_timezone(&self.zone))
            .ok()?;
        Some(LocalTime {
            year: t.year().try_into().ok()?,
            month: t.month().try_into().ok()?,
            day: t.day_of_month().try_into().ok()?,
            hour: t.hour().try_into().ok()?,
            minute: t.minute().try_into().ok()?,
            second: t.second().try_into().ok()?,
        })
    }
}

// ------------------------------------------------------ what isn't whole yet

/// The folders and zips that aren't whole yet, in a file: what is in it at
/// the next start was left by a crash, a power cut or a stick that was pulled
/// out. Nothing but what is on this list is ever removed.
struct Parts {
    file: PathBuf,
    /// As `file://` addresses, which can hold any name.
    uris: Mutex<Vec<String>>,
}

fn read_parts(file: &Path) -> Vec<String> {
    let short = fs::symlink_metadata(file).is_ok_and(|m| m.is_file() && m.len() <= MAX_LIST_BYTES);
    short
        .then(|| fs::read(file).ok())
        .flatten()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// What `uri` names, when it is something a job made.
fn part_at(uri: &str) -> Option<PathBuf> {
    let (path, _) = glib::filename_from_uri(uri).ok()?;
    let name = path.file_name()?.to_string_lossy().into_owned();
    (name.starts_with('.') && name.ends_with(PART)).then_some(path)
}

impl Parts {
    /// Changes the list and writes it. A disk that is full keeps nobody from
    /// using a stick: without the list, only the cleaning up is lost.
    fn change(&self, how: impl FnOnce(&mut Vec<String>)) {
        let mut uris = self.uris.lock().unwrap_or_else(PoisonError::into_inner);
        how(&mut uris);
        if uris.is_empty() {
            let _ = fs::remove_file(&self.file);
        } else if let Ok(text) = serde_json::to_vec(&*uris) {
            let _ = write_private(&self.file, &text);
        }
    }

    fn add(&self, part: &Path) {
        let Ok(uri) = glib::filename_to_uri(part, None) else {
            return;
        };
        self.change(|uris| {
            uris.push(uri.into());
            let over = uris.len().saturating_sub(MAX_PARTS);
            uris.drain(..over);
        });
    }

    /// Takes `part` off the list, when it has its real name or is removed.
    fn forget(&self, part: &Path) {
        if !exists(part) {
            self.change(|uris| uris.retain(|u| part_at(u).as_deref() != Some(part)));
        }
    }

    /// Removes what the last run left.
    fn clean(&self, left: &[String]) {
        let done = |uri: &String| {
            let Some(part) = part_at(uri) else {
                return true;
            };
            // Its disk isn't there now. The next start looks again.
            if !part.parent().is_some_and(Path::is_dir) {
                return false;
            }
            remove(&part);
            !exists(&part)
        };
        let gone: Vec<&String> = left.iter().filter(|uri| done(uri)).collect();
        self.change(|uris| uris.retain(|u| !gone.contains(&u)));
    }
}

#[cfg(test)]
mod tests;
