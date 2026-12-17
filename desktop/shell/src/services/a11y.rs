//! GNOME's accessibility settings, followed live (Task 31): high contrast,
//! animations (and the newer reduced-motion key, where the schema has it)
//! and the text scale. The rules are [`pikko_shell_core::a11y`]'s.
//!
//! A schema that isn't installed is never opened (GIO would abort); its
//! keys keep their defaults. Handlers are connected before the keys are
//! first read, as GSettings sends `changed` only for keys read once.

use std::rc::Rc;

use gtk4::gio;
use gtk4::prelude::*;
use pikko_shell_core::a11y::{
    A11Y_SCHEMA, A11yPrefs, ANIMATIONS_KEY, HIGH_CONTRAST_KEY, INTERFACE_SCHEMA,
    REDUCED_MOTION_KEY, TEXT_SCALE_KEY,
};

/// The settings being followed, kept for the shell's life.
pub struct Watch {
    _settings: Vec<gio::Settings>,
}

/// `schema`, when it is installed, with the keys it has.
fn open(schema: &str) -> Option<(gio::Settings, gio::SettingsSchema)> {
    let found = gio::SettingsSchemaSource::default()?.lookup(schema, true)?;
    Some((gio::Settings::new(schema), found))
}

fn read(
    a11y: Option<&(gio::Settings, gio::SettingsSchema)>,
    iface: Option<&(gio::Settings, gio::SettingsSchema)>,
) -> A11yPrefs {
    let mut p = A11yPrefs::default();
    let has = |s: &(gio::Settings, gio::SettingsSchema), k: &str| s.1.has_key(k);
    if let Some(s) = a11y {
        if has(s, HIGH_CONTRAST_KEY) {
            p.high_contrast = s.0.boolean(HIGH_CONTRAST_KEY);
        }
        if has(s, REDUCED_MOTION_KEY) {
            p.reduced_motion = s.0.boolean(REDUCED_MOTION_KEY);
        }
    }
    if let Some(s) = iface {
        if has(s, ANIMATIONS_KEY) {
            p.enable_animations = s.0.boolean(ANIMATIONS_KEY);
        }
        if has(s, TEXT_SCALE_KEY) {
            p.text_scaling_factor = s.0.double(TEXT_SCALE_KEY);
        }
    }
    p
}

/// The settings now; `changed` gets them again after every change.
pub fn watch(changed: impl Fn(A11yPrefs) + 'static) -> (A11yPrefs, Watch) {
    let a11y = open(A11Y_SCHEMA).map(Rc::new);
    let iface = open(INTERFACE_SCHEMA).map(Rc::new);
    let changed = Rc::new(changed);
    let mut kept = Vec::new();
    for s in [&a11y, &iface].into_iter().flatten() {
        let (a, i, f) = (a11y.clone(), iface.clone(), changed.clone());
        s.0.connect_changed(None, move |_, _| f(read(a.as_deref(), i.as_deref())));
        kept.push(s.0.clone());
    }
    (
        read(a11y.as_deref(), iface.as_deref()),
        Watch { _settings: kept },
    )
}
