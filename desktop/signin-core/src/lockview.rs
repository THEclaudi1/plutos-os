//! The shell's reconciliation with logind and systemd. It never clears the hint.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LockView {
    pub hint: bool,
    pub unit_active: bool,
    pub covered: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockCmd {
    SetHint(bool),
    StartUnit,
    ResetFailedThenStartUnit,
}

pub fn on_request(v: &LockView) -> Vec<LockCmd> {
    if !v.hint {
        vec![LockCmd::SetHint(true), LockCmd::StartUnit]
    } else if !v.unit_active {
        vec![LockCmd::ResetFailedThenStartUnit]
    } else {
        vec![]
    }
}

pub fn reconcile(v: &LockView) -> Vec<LockCmd> {
    let mut out = vec![];
    if v.covered && !v.hint {
        out.push(LockCmd::SetHint(true));
    }
    if (v.hint || v.covered) && !v.unit_active {
        out.push(LockCmd::ResetFailedThenStartUnit);
    }
    out
}
