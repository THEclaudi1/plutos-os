//! The profile dialog: a small window over `profiles::Config`.

use std::cell::RefCell;
use std::rc::Rc;

use gtk4::prelude::*;
use pikko_apps_core::term::profiles::{MAX_PROFILES, Profile, Scheme};

use crate::app::{default_profile, user_shell};
use crate::window::Window;

const SCHEMES: [(&str, Scheme); 4] = [
    ("Follow the system", Scheme::FollowSystem),
    ("Light", Scheme::Light),
    ("Dark", Scheme::Dark),
    ("High contrast", Scheme::HighContrast),
];

pub fn show(parent: &Rc<Window>) {
    let ctx = parent.ctx.clone();
    let dlg = gtk4::Window::builder()
        .transient_for(&parent.win)
        .modal(true)
        .title("Profiles")
        .default_width(420)
        .build();
    let grid = gtk4::Grid::new();
    grid.set_row_spacing(8);
    grid.set_column_spacing(12);
    {
        let m = grid.clone().upcast::<gtk4::Widget>();
        m.set_margin_start(16);
        m.set_margin_end(16);
        m.set_margin_top(16);
        m.set_margin_bottom(16);
    }

    let etc = std::fs::read_to_string("/etc/shells").unwrap_or_default();
    let shells = pikko_apps_core::term::profiles::available_shells(&etc, &|p| {
        std::path::Path::new(p).is_file()
    });
    let work: Rc<RefCell<Vec<Profile>>> =
        Rc::new(RefCell::new(ctx.config.borrow().profiles.clone()));
    let current = Rc::new(RefCell::new(0usize));

    let list = gtk4::DropDown::from_strings(&[]);
    let name = gtk4::Entry::new();
    let shell =
        gtk4::DropDown::from_strings(&shells.iter().map(String::as_str).collect::<Vec<_>>());
    let font = gtk4::Entry::new();
    let size = gtk4::SpinButton::with_range(6.0, 72.0, 1.0);
    let scheme = gtk4::DropDown::from_strings(&SCHEMES.map(|s| s.0));
    let start = gtk4::Entry::new();
    start.set_placeholder_text(Some("Home folder"));
    let copy = gtk4::Switch::new();
    copy.set_halign(gtk4::Align::Start);

    let rows: [(&str, &gtk4::Widget); 8] = [
        ("Profile", list.upcast_ref()),
        ("Name", name.upcast_ref()),
        ("Shell", shell.upcast_ref()),
        ("Font", font.upcast_ref()),
        ("Size", size.upcast_ref()),
        ("Colours", scheme.upcast_ref()),
        ("Start in", start.upcast_ref()),
        ("Copy when selected", copy.upcast_ref()),
    ];
    for (i, (label, w)) in rows.iter().enumerate() {
        let l = gtk4::Label::new(Some(label));
        l.set_xalign(0.0);
        w.set_hexpand(true);
        grid.attach(&l, 0, i as i32, 1, 1);
        grid.attach(*w, 1, i as i32, 1, 1);
    }

    let load = {
        let (work, name, shell, font, size, scheme, start, copy, shells) = (
            work.clone(),
            name.clone(),
            shell.clone(),
            font.clone(),
            size.clone(),
            scheme.clone(),
            start.clone(),
            copy.clone(),
            shells.clone(),
        );
        Rc::new(move |i: usize| {
            let w = work.borrow();
            let Some(p) = w.get(i) else { return };
            name.set_text(&p.name);
            if let Some(pos) = shells.iter().position(|s| *s == p.shell) {
                shell.set_selected(pos as u32);
            }
            font.set_text(&p.font);
            size.set_value(p.size as f64);
            scheme.set_selected(SCHEMES.iter().position(|s| s.1 == p.scheme).unwrap_or(0) as u32);
            start.set_text(p.start_dir.as_deref().unwrap_or(""));
            copy.set_active(p.copy_on_select);
        })
    };
    let store = {
        let (work, current, name, shell, font, size, scheme, start, copy, shells) = (
            work.clone(),
            current.clone(),
            name.clone(),
            shell.clone(),
            font.clone(),
            size.clone(),
            scheme.clone(),
            start.clone(),
            copy.clone(),
            shells.clone(),
        );
        Rc::new(move || {
            let mut w = work.borrow_mut();
            let Some(p) = w.get_mut(*current.borrow()) else {
                return;
            };
            let n = name.text().trim().to_string();
            if !n.is_empty() {
                p.name = n;
            }
            if let Some(s) = shells.get(shell.selected() as usize) {
                p.shell = s.clone();
            }
            p.font = font.text().trim().to_string();
            p.size = size.value() as u32;
            p.scheme = SCHEMES
                .get(scheme.selected() as usize)
                .map(|s| s.1)
                .unwrap_or(Scheme::FollowSystem);
            let s = start.text().trim().to_string();
            p.start_dir = if s.is_empty() { None } else { Some(s) };
            p.copy_on_select = copy.is_active();
        })
    };
    let refill = {
        let (work, list) = (work.clone(), list.clone());
        Rc::new(move |select: usize| {
            let names: Vec<String> = work.borrow().iter().map(|p| p.name.clone()).collect();
            let refs: Vec<&str> = names.iter().map(String::as_str).collect();
            list.set_model(Some(&gtk4::StringList::new(&refs)));
            list.set_selected(select as u32);
        })
    };
    refill(0);
    load(0);
    {
        let (current, load, store) = (current.clone(), load.clone(), store.clone());
        list.connect_selected_notify(move |l| {
            store();
            *current.borrow_mut() = l.selected() as usize;
            load(l.selected() as usize);
        });
    }

    let buttons = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    buttons.set_halign(gtk4::Align::End);
    let add = gtk4::Button::with_label("Add profile");
    let del = gtk4::Button::with_label("Delete");
    let cancel = gtk4::Button::with_label("Cancel");
    let save = gtk4::Button::with_label("Save");
    save.add_css_class("suggested-action");
    for b in [&add, &del, &cancel, &save] {
        buttons.append(b);
    }
    grid.attach(&buttons, 0, rows.len() as i32, 2, 1);
    dlg.set_child(Some(&grid));

    {
        let (work, current, refill, load, store) = (
            work.clone(),
            current.clone(),
            refill.clone(),
            load.clone(),
            store.clone(),
        );
        add.connect_clicked(move |_| {
            store();
            if work.borrow().len() >= MAX_PROFILES {
                return;
            }
            let mut p = default_profile(&user_shell());
            let n = work.borrow().len() + 1;
            p.id = format!("profile-{n}");
            while work.borrow().iter().any(|q| q.id == p.id) {
                p.id.push('x');
            }
            p.name = format!("Profile {n}");
            work.borrow_mut().push(p);
            let last = work.borrow().len() - 1;
            *current.borrow_mut() = last;
            refill(last);
            load(last);
        });
    }
    {
        let (work, current, refill, load) =
            (work.clone(), current.clone(), refill.clone(), load.clone());
        del.connect_clicked(move |_| {
            if work.borrow().len() <= 1 {
                return;
            }
            let i = *current.borrow();
            work.borrow_mut().remove(i);
            *current.borrow_mut() = 0;
            refill(0);
            load(0);
        });
    }
    {
        let dlg = dlg.clone();
        cancel.connect_clicked(move |_| dlg.close());
    }
    {
        let (dlg, parent, work, store) = (dlg.clone(), parent.clone(), work.clone(), store.clone());
        save.connect_clicked(move |_| {
            store();
            {
                let mut c = ctx.config.borrow_mut();
                c.profiles = work.borrow().clone();
                if c.default_profile
                    .as_ref()
                    .is_some_and(|d| !c.profiles.iter().any(|p| &p.id == d))
                {
                    c.default_profile = None;
                }
            }
            if let Err(e) = ctx.save_config() {
                eprintln!("pikko-terminal: could not save profiles: {e}");
            }
            ctx.refresh_all();
            dlg.close();
            if let Some(t) = parent.current_tab() {
                t.grab_focus();
            }
        });
    }
    dlg.present();
}
