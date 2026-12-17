//! The `GcrPrompt` GObject Pikko hands to libgcr: `GcrSystemPrompter` makes
//! one per request (`g_object_new`), sets its properties, calls
//! `prompt_password_async` or `prompt_confirm_async`, reads the answer in the
//! matching `*_finish` (and `choice-chosen`), and calls `prompt_close` when
//! the request is over. gnome-keyring's D-Bus protocol and the secret
//! exchange that carries the password stay inside libgcr.
//!
//! Everything here runs on the GLib main loop of the thread that registered
//! the prompter. A request is handed to the registered [`KeyringUi`] on that
//! loop; its answer completes a `GTask`.
//!
//! - The password handed back to libgcr is a C string owned by the prompt
//!   (as `gcr_prompt_password_finish` documents); it is overwritten with
//!   zeros when the prompt closes, when the next request starts, and when
//!   the prompt is finalized. It is never logged.
//! - A cancel, a close, a failed request or no registered UI all answer
//!   "no" (a NULL password, `GCR_PROMPT_REPLY_CANCEL`): nothing is ever
//!   answered "yes" by default.

use std::cell::{Cell, RefCell};
use std::ffi::CString;
use std::os::raw::{c_char, c_int};
use std::sync::atomic::Ordering;
use std::sync::{Arc, LazyLock, Mutex};

use futures_util::future::{AbortHandle, Abortable};
use glib::prelude::*;
use glib::subclass::prelude::*;
use glib::translate::*;
use glib::{ParamSpec, ParamSpecOverride, Value};
use secrecy::ExposeSecret;
use zeroize::Zeroize;

use crate::{KeyringRequest, KeyringUi, ffi};

glib::wrapper! {
    /// The `GcrPrompt` interface.
    pub struct Prompt(Interface<ffi::GcrPrompt, ffi::GcrPromptInterface>);

    match fn {
        type_ => || ffi::gcr_prompt_get_type(),
    }
}

glib::wrapper! {
    /// Pikko's keyring prompt.
    pub struct KeyringPrompt(ObjectSubclass<imp::KeyringPrompt>) @implements Prompt;
}

/// The UI every new prompt hands its requests to (set by `register`).
static UI: Mutex<Option<Arc<dyn KeyringUi>>> = Mutex::new(None);

pub(crate) fn set_ui(ui: Option<Arc<dyn KeyringUi>>) {
    *UI.lock().unwrap_or_else(|e| e.into_inner()) = ui;
}

fn current_ui() -> Option<Arc<dyn KeyringUi>> {
    UI.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The `GType` of the prompt class, for `gcr_system_prompter_new`.
pub(crate) fn prompt_type() -> glib::Type {
    KeyringPrompt::static_type()
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Password,
    Confirm,
}

/// What libgcr set through the properties.
#[derive(Default)]
struct Props {
    title: String,
    message: String,
    description: String,
    warning: String,
    choice_label: String,
    caller_window: String,
    continue_label: String,
    cancel_label: String,
    password_new: bool,
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct KeyringPrompt {
        pub(super) props: RefCell<Props>,
        pub(super) choice_chosen: Cell<bool>,
        /// The open request, so a close can cancel it.
        pub(super) pending: RefCell<Option<AbortHandle>>,
        /// The password last answered, as a C string for libgcr to read.
        pub(super) secret: RefCell<Option<CString>>,
        /// The last confirm answer.
        pub(super) reply: Cell<c_int>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for KeyringPrompt {
        const NAME: &'static str = "PikkoKeyringPrompt";
        type Type = super::KeyringPrompt;
        type ParentType = glib::Object;
        type Interfaces = (super::Prompt,);
    }

    impl ObjectImpl for KeyringPrompt {
        fn properties() -> &'static [ParamSpec] {
            // Every property of the GcrPrompt interface must be overridden
            // by the class that implements it.
            static PROPS: LazyLock<Vec<ParamSpec>> = LazyLock::new(|| {
                [
                    "title",
                    "message",
                    "description",
                    "warning",
                    "choice-label",
                    "choice-chosen",
                    "password-new",
                    "password-strength",
                    "caller-window",
                    "continue-label",
                    "cancel-label",
                ]
                .into_iter()
                .map(ParamSpecOverride::for_interface::<super::Prompt>)
                .collect()
            });
            PROPS.as_slice()
        }

        fn set_property(&self, _id: usize, value: &Value, pspec: &ParamSpec) {
            let text = || {
                value
                    .get::<Option<String>>()
                    .ok()
                    .flatten()
                    .unwrap_or_default()
            };
            let flag = || value.get::<bool>().unwrap_or(false);
            let mut p = self.props.borrow_mut();
            match pspec.name() {
                "title" => p.title = text(),
                "message" => p.message = text(),
                "description" => p.description = text(),
                "warning" => p.warning = text(),
                "choice-label" => p.choice_label = text(),
                "caller-window" => p.caller_window = text(),
                "continue-label" => p.continue_label = text(),
                "cancel-label" => p.cancel_label = text(),
                "password-new" => p.password_new = flag(),
                "choice-chosen" => self.choice_chosen.set(flag()),
                // password-strength is read-only.
                _ => {}
            }
        }

        fn property(&self, _id: usize, pspec: &ParamSpec) -> Value {
            let p = self.props.borrow();
            match pspec.name() {
                "title" => p.title.to_value(),
                "message" => p.message.to_value(),
                "description" => p.description.to_value(),
                "warning" => p.warning.to_value(),
                "choice-label" => p.choice_label.to_value(),
                "caller-window" => p.caller_window.to_value(),
                "continue-label" => p.continue_label.to_value(),
                "cancel-label" => p.cancel_label.to_value(),
                "password-new" => p.password_new.to_value(),
                "choice-chosen" => self.choice_chosen.get().to_value(),
                // Pikko does not rate passwords.
                "password-strength" => 0i32.to_value(),
                _ => Value::from_type(pspec.value_type()),
            }
        }
    }

    impl Drop for KeyringPrompt {
        fn drop(&mut self) {
            self.wipe();
        }
    }

    impl KeyringPrompt {
        /// Overwrites the stored password.
        pub(super) fn wipe(&self) {
            if let Some(s) = self.secret.borrow_mut().take() {
                let mut bytes = s.into_bytes_with_nul();
                bytes.zeroize();
            }
        }

        /// The request libgcr set up.
        pub(super) fn request(
            &self,
            chosen: &Arc<std::sync::atomic::AtomicBool>,
        ) -> KeyringRequest {
            let p = self.props.borrow();
            let or = |s: &str, d: &str| {
                if s.is_empty() {
                    d.to_owned()
                } else {
                    s.to_owned()
                }
            };
            KeyringRequest {
                title: p.title.clone(),
                message: p.message.clone(),
                description: p.description.clone(),
                warning: p.warning.clone(),
                choice_label: p.choice_label.clone(),
                password_new: p.password_new,
                continue_label: or(&p.continue_label, "Continue"),
                cancel_label: or(&p.cancel_label, "Cancel"),
                choice_chosen: chosen.clone(),
            }
        }
    }
}

unsafe impl IsImplementable<imp::KeyringPrompt> for Prompt {
    fn interface_init(iface: &mut glib::Interface<Self>) {
        let iface = iface.as_mut();
        iface.prompt_password_async = Some(password_async);
        iface.prompt_password_finish = Some(password_finish);
        iface.prompt_confirm_async = Some(confirm_async);
        iface.prompt_confirm_finish = Some(confirm_finish);
        iface.prompt_close = Some(close);
    }
}

/// The prompt object behind a `GcrPrompt*` libgcr passes in.
///
/// # Safety
/// `prompt` is a live instance of [`KeyringPrompt`] (the only class that
/// installs these vfuncs).
unsafe fn prompt_of(prompt: *mut ffi::GcrPrompt) -> KeyringPrompt {
    unsafe { from_glib_none(prompt as *mut <KeyringPrompt as ObjectType>::GlibType) }
}

unsafe extern "C" fn password_async(
    prompt: *mut ffi::GcrPrompt,
    cancellable: *mut gio::ffi::GCancellable,
    callback: gio::ffi::GAsyncReadyCallback,
    user_data: glib::ffi::gpointer,
) {
    unsafe { begin(prompt, cancellable, callback, user_data, Kind::Password) }
}

unsafe extern "C" fn confirm_async(
    prompt: *mut ffi::GcrPrompt,
    cancellable: *mut gio::ffi::GCancellable,
    callback: gio::ffi::GAsyncReadyCallback,
    user_data: glib::ffi::gpointer,
) {
    unsafe { begin(prompt, cancellable, callback, user_data, Kind::Confirm) }
}

/// A `GTask` that is answered exactly once (dropping it unanswered answers
/// "no", so libgcr is never left waiting).
struct Answer {
    task: *mut gio::ffi::GTask,
}

impl Answer {
    fn send(mut self, yes: bool) {
        let task = std::mem::replace(&mut self.task, std::ptr::null_mut());
        if task.is_null() {
            return;
        }
        unsafe {
            gio::ffi::g_task_return_boolean(task, yes.into_glib());
            glib::gobject_ffi::g_object_unref(task as *mut _);
        }
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        let task = std::mem::replace(&mut self.task, std::ptr::null_mut());
        if !task.is_null() {
            unsafe {
                gio::ffi::g_task_return_boolean(task, 0);
                glib::gobject_ffi::g_object_unref(task as *mut _);
            }
        }
    }
}

unsafe fn begin(
    prompt: *mut ffi::GcrPrompt,
    cancellable: *mut gio::ffi::GCancellable,
    callback: gio::ffi::GAsyncReadyCallback,
    user_data: glib::ffi::gpointer,
    kind: Kind,
) {
    let obj = unsafe { prompt_of(prompt) };
    let task = unsafe {
        gio::ffi::g_task_new(
            obj.as_ptr() as *mut glib::gobject_ffi::GObject,
            cancellable,
            callback,
            user_data,
        )
    };
    let answer = Answer { task };
    let imp = obj.imp();
    // A new request ends the last one's password.
    imp.wipe();
    imp.choice_chosen.set(false);
    imp.reply.set(ffi::GCR_PROMPT_REPLY_CANCEL);
    let Some(ui) = current_ui() else {
        // No UI registered: the answer is no.
        glib::idle_add_local_once(move || answer.send(false));
        return;
    };
    let chosen = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let req = imp.request(&chosen);
    let (handle, reg) = AbortHandle::new_pair();
    // Only one request per prompt object (libgcr makes one per request).
    if let Some(old) = imp.pending.borrow_mut().replace(handle) {
        old.abort();
    }
    let work = Abortable::new(
        async move {
            match kind {
                Kind::Password => ui.password(&req).await.map(Some),
                Kind::Confirm => ui.confirm(&req).await.then_some(None),
            }
        },
        reg,
    );
    glib::spawn_future_local(async move {
        // Ok(Some(Some(pw))): a password; Ok(Some(None)): confirmed;
        // Ok(None) or Err(_): cancelled or closed.
        let result = work.await;
        imp_done(&obj, result.ok().flatten(), &chosen, kind, answer);
    });
}

type Outcome = Option<Option<secrecy::SecretString>>;

fn imp_done(
    obj: &KeyringPrompt,
    outcome: Outcome,
    chosen: &Arc<std::sync::atomic::AtomicBool>,
    kind: Kind,
    answer: Answer,
) {
    let imp = obj.imp();
    imp.pending.borrow_mut().take();
    // `outcome` for a password is Some(Some(pw)) after the flatten above only
    // when the UI returned a password; a cancelled password is None.
    let yes = match (kind, outcome) {
        (Kind::Password, Some(Some(pw))) => match CString::new(pw.expose_secret()) {
            Ok(c) => {
                *imp.secret.borrow_mut() = Some(c);
                true
            }
            // A password with a NUL byte can't be handed on as a C string.
            Err(_) => false,
        },
        (Kind::Confirm, Some(None)) => {
            imp.reply.set(ffi::GCR_PROMPT_REPLY_CONTINUE);
            true
        }
        _ => false,
    };
    if yes {
        imp.choice_chosen.set(chosen.load(Ordering::SeqCst));
    }
    answer.send(yes);
}

unsafe extern "C" fn password_finish(
    prompt: *mut ffi::GcrPrompt,
    result: *mut gio::ffi::GAsyncResult,
    error: *mut *mut glib::ffi::GError,
) -> *const c_char {
    let task = result as *mut gio::ffi::GTask;
    if unsafe { gio::ffi::g_task_propagate_boolean(task, error) } == 0 {
        return std::ptr::null();
    }
    let obj = unsafe { prompt_of(prompt) };
    // The pointer stays valid while the prompt keeps the string (until the
    // next request, close or finalize), as libgcr documents.
    match obj.imp().secret.borrow().as_ref() {
        Some(s) => s.as_ptr(),
        None => std::ptr::null(),
    }
}

unsafe extern "C" fn confirm_finish(
    prompt: *mut ffi::GcrPrompt,
    result: *mut gio::ffi::GAsyncResult,
    error: *mut *mut glib::ffi::GError,
) -> c_int {
    let task = result as *mut gio::ffi::GTask;
    if unsafe { gio::ffi::g_task_propagate_boolean(task, error) } == 0 {
        return ffi::GCR_PROMPT_REPLY_CANCEL;
    }
    let obj = unsafe { prompt_of(prompt) };
    obj.imp().reply.get()
}

unsafe extern "C" fn close(prompt: *mut ffi::GcrPrompt) {
    let obj = unsafe { prompt_of(prompt) };
    let imp = obj.imp();
    if let Some(h) = imp.pending.borrow_mut().take() {
        // The request's future is dropped, which takes the card away, and
        // the task is answered "no".
        h.abort();
    }
    imp.wipe();
    if let Some(ui) = current_ui() {
        ui.close();
    }
}
