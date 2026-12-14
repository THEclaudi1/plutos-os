//! The few items of `libgcr-base-3` that Pikko uses, declared by hand
//! (gcr 3.41, `gcr/gcr-prompt.h` and `gcr/gcr-system-prompter.h`). Nothing
//! else of gcr is touched.

use std::os::raw::{c_char, c_int};

use gio::ffi::{GAsyncReadyCallback, GAsyncResult, GCancellable, GDBusConnection};
use glib::ffi::{GError, GType, gboolean, gpointer};
use glib::gobject_ffi::GTypeInterface;

/// `GcrPrompt`: an interface, so only ever used behind a pointer.
#[repr(C)]
pub struct GcrPrompt {
    _private: [u8; 0],
}

/// `GcrSystemPrompter`: a GObject owned through its pointer.
#[repr(C)]
pub struct GcrSystemPrompter {
    _private: [u8; 0],
}

pub type PromptAsync =
    unsafe extern "C" fn(*mut GcrPrompt, *mut GCancellable, GAsyncReadyCallback, gpointer);

/// `GcrPromptInterface`. gcr ends it with padding that is left out here:
/// the object system allocates the real size, and a shorter view only ever
/// reads the fields below.
#[repr(C)]
#[derive(Copy, Clone)]
pub struct GcrPromptInterface {
    pub parent_iface: GTypeInterface,
    pub prompt_password_async: Option<PromptAsync>,
    pub prompt_password_finish: Option<
        unsafe extern "C" fn(*mut GcrPrompt, *mut GAsyncResult, *mut *mut GError) -> *const c_char,
    >,
    pub prompt_confirm_async: Option<PromptAsync>,
    pub prompt_confirm_finish:
        Option<unsafe extern "C" fn(*mut GcrPrompt, *mut GAsyncResult, *mut *mut GError) -> c_int>,
    pub prompt_close: Option<unsafe extern "C" fn(*mut GcrPrompt)>,
}

/// `GcrPromptReply`.
pub const GCR_PROMPT_REPLY_CANCEL: c_int = 0;
pub const GCR_PROMPT_REPLY_CONTINUE: c_int = 1;

/// `GcrSystemPrompterMode`.
pub const GCR_SYSTEM_PROMPTER_SINGLE: c_int = 0;
pub const GCR_SYSTEM_PROMPTER_MULTIPLE: c_int = 1;

#[link(name = "gcr-base-3")]
unsafe extern "C" {
    pub fn gcr_prompt_get_type() -> GType;
    pub fn gcr_system_prompter_new(mode: c_int, prompt_type: GType) -> *mut GcrSystemPrompter;
    pub fn gcr_system_prompter_register(
        this: *mut GcrSystemPrompter,
        connection: *mut GDBusConnection,
    );
    pub fn gcr_system_prompter_unregister(this: *mut GcrSystemPrompter, wait: gboolean);
}
