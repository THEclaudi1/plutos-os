//! The pure part of the recovery menu: which choices are shown for this machine.

/// What the menu needs to know about the machine. Gathered once at start-up.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MachineFacts {
    /// The root filesystem is btrfs (snapshots exist only there).
    pub root_is_btrfs: bool,
    /// How many saved versions `pikko-snapup list` knows about.
    pub saved_versions: usize,
    /// This machine was converted from the Ubuntu desktop and the journal can still undo it.
    pub converted: bool,
}

/// What a numbered choice does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    GoBackToYesterday,
    RepairPackages,
    ResetSettings,
    BackToUbuntu,
    OpenTerminal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub number: u8,
    pub action: Action,
    pub title: &'static str,
    /// What the person is asked before anything happens; they must answer `y`.
    pub asks: &'static str,
}

const YESTERDAY: Choice = Choice {
    number: 1,
    action: Action::GoBackToYesterday,
    title: "Go back to yesterday",
    asks: "Start the computer from an earlier saved version? Your files are not changed.",
};
const REPAIR: Choice = Choice {
    number: 2,
    action: Action::RepairPackages,
    title: "Repair packages",
    asks: "Finish and repair half-installed programs? This needs the internet if something is missing.",
};
const RESET: Choice = Choice {
    number: 3,
    action: Action::ResetSettings,
    title: "Reset Plutos's settings",
    asks: "Set Plutos's settings back to the way they came? The old settings are kept beside them, nothing is deleted.",
};
const UBUNTU: Choice = Choice {
    number: 4,
    action: Action::BackToUbuntu,
    title: "Go back to the Ubuntu desktop",
    asks: "Switch this computer back to the Ubuntu desktop? Your files and programs stay.",
};
const TERMINAL: Choice = Choice {
    number: 5,
    action: Action::OpenTerminal,
    title: "Open a terminal",
    asks: "Open a terminal for one of the people on this computer? You will be asked for their password.",
};

/// The choices to show, numbered 1 to 5 as always (a hidden choice leaves its number unused, so
/// the numbers in the help text and in the founder's notes never change meaning).
pub fn menu(facts: &MachineFacts) -> Vec<Choice> {
    let mut v = Vec::new();
    if facts.root_is_btrfs && facts.saved_versions > 0 {
        v.push(YESTERDAY);
    }
    v.push(REPAIR);
    v.push(RESET);
    if facts.converted {
        v.push(UBUNTU);
    }
    v.push(TERMINAL);
    v
}
