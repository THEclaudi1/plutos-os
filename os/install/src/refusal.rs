//! Why the installer says no, in words a person can act on.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Refusal {
    BitLocker,
    IntelRst,
    DiskErrors,
    WindowsHibernated,
    WindowsMarkedForCheck,
    /// Produced by the pre-install checks from `power_ok`, not by `plan`.
    NeedPower {
        percent: Option<u8>,
    },
    /// `have_mb` is the largest existing free extent.
    NotEnoughSpace {
        need_mb: u64,
        have_mb: u64,
    },
    BiosBoot,
    NoUefiWindows,
    DiskNameMismatch,
    UnsupportedLayout(String),
    /// An earlier install on this drive stopped, cannot carry on (the drive
    /// changed since), and left partitions of its own (`leftover_mb` in all).
    /// Pikko never removes them by itself: that could harm Windows.
    UnfinishedInstall {
        leftover_mb: u64,
        /// The attempt was a Replace that had started rewriting the drive:
        /// Windows is no longer there whole, so there is nothing to keep.
        replace_started: bool,
    },
}

fn gb(mb: u64) -> String {
    let tenths = (mb * 10).div_ceil(1024);
    if tenths.is_multiple_of(10) {
        format!("{} GB", tenths / 10)
    } else {
        format!("{}.{} GB", tenths / 10, tenths % 10)
    }
}

impl Refusal {
    pub fn words(&self) -> String {
        match self {
            Refusal::BitLocker => {
                "Windows has locked this drive with BitLocker. Before installing, \
                start Windows, open Settings, search for \"BitLocker\", and choose to suspend \
                protection. Then restart and try again. Nothing was changed."
                    .into()
            }
            Refusal::IntelRst => "This computer's drive is set to a mode (Intel RST/RAID) that \
                Plutos OS can't see yet. Changing it can stop Windows from starting, so we have \
                not touched anything. You can still try Plutos OS from this stick."
                .into(),
            Refusal::DiskErrors => "The drive reports errors, so we won't write to it. Back up \
                what matters and have the drive checked. Nothing was changed."
                .into(),
            Refusal::WindowsHibernated => "Windows was put to sleep deeply (hibernation or fast \
                startup) and hasn't shut down fully. In Windows, choose Restart (not Shut down), \
                or turn off Fast startup. Then try again. Nothing was changed."
                .into(),
            Refusal::WindowsMarkedForCheck => "Windows wants to check its disk. Start Windows \
                once, let it finish, shut it down fully (not Sleep), then try again. Nothing was \
                changed."
                .into(),
            Refusal::NeedPower { percent } => match percent {
                Some(p) => format!(
                    "The battery is at {p}%. Plug in the charger before installing, or wait until \
                     it is above 50%."
                ),
                None => "Plug in the charger before installing.".into(),
            },
            Refusal::NotEnoughSpace { need_mb, have_mb } => format!(
                "There isn't enough free space beside Windows. Plutos OS needs {} and the largest \
                 free gap on this drive is {}. Plutos never shrinks Windows itself. To make room: \
                 start Windows, open Disk Management, right-click the C: drive and choose \
                 \"Shrink Volume\", or run the Plutos Windows assistant, which does it for you. \
                 Then start the installer again. Or choose Replace to use the whole drive, which \
                 erases everything on it.",
                gb(*need_mb),
                gb(*have_mb)
            ),
            Refusal::BiosBoot => "This computer starts in an older way. Plutos OS can't be \
                installed on it yet. You can still try it."
                .into(),
            Refusal::NoUefiWindows => "Windows on this computer starts in an older way, so \
                Plutos OS can't be installed beside it. You can still replace the whole drive, or \
                set things up yourself with Advanced."
                .into(),
            Refusal::DiskNameMismatch => "The name you typed doesn't match the drive's name \
                exactly. Type it again, with the same capital letters and no extra spaces."
                .into(),
            Refusal::UnfinishedInstall {
                leftover_mb,
                replace_started: false,
            } => format!(
                "An earlier install of Plutos OS on this drive stopped part way, and the drive \
                 has changed since, so it can't carry on. It left new partitions of about {} \
                 right after Windows, which have no drive letter. Plutos won't remove them by \
                 itself, because a mistake there could harm Windows. To keep Windows: start \
                 Windows, open Disk Management, delete only the partitions with no drive \
                 letter that add up to about {}, then start the installer again. Or choose \
                 Replace to use the whole drive, which erases everything on it.",
                gb(*leftover_mb),
                gb(*leftover_mb)
            ),
            Refusal::UnfinishedInstall {
                leftover_mb,
                replace_started: true,
            } => format!(
                "An earlier install of Plutos OS was replacing everything on this drive and \
                 stopped part way, so what was on the drive before is already gone. The drive \
                 has changed since, so that install can't carry on. It left about {} of new \
                 partitions. Choose Replace to start again on the whole drive; it erases \
                 everything on it.",
                gb(*leftover_mb)
            ),
            Refusal::UnsupportedLayout(why) => format!(
                "This drive is set up in a way the installer doesn't handle yet ({why}). Nothing \
                 was changed. You can still try Plutos OS."
            ),
        }
    }
}
