use super::{BranchId, DisclosureFingerprint};
/// What moved on the branch a cursor follows, as its reader observes it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Moved {
    /// Commits the reader may observe something of.
    pub(crate) commits: usize,
    /// What the cursor missed: deliveries it fell behind on, commits it
    /// could not be told about, or moves of the reader's posture. Any lag
    /// means re-reading from the head under the authority now.
    pub(crate) lagged: u64,
    /// The posture the reader's moved to last through nothing it
    /// observes, with no lag after it, drained in one poll with the
    /// commits and the lag: nothing to evaluate, yet its posture's
    /// fingerprint moved.
    pub(crate) readopted: Option<DisclosureFingerprint>,
    /// The branch of the selection left on a branch or display reader switch.
    pub(crate) left: Option<BranchId>,
}

impl Moved {
    pub(in crate::live) fn posture(self) -> bool {
        self.lagged > 0 || self.left.is_some()
    }

    pub(crate) fn any(self) -> bool {
        self.commits > 0 || self.posture()
    }

    /// This movement, then `later`. The branch left is the one the first
    /// switch left, and the posture adopted is the last.
    pub(super) fn then(self, later: Self) -> Self {
        Self {
            commits: self.commits + later.commits,
            lagged: self.lagged + later.lagged,
            readopted: later.readopted.or(self.readopted),
            left: self.left.or(later.left),
        }
    }

    /// The part a reader is owed: a posture adopted through nothing it
    /// observes is never one.
    pub(super) fn disclosed(self) -> Self {
        Self {
            readopted: None,
            ..self
        }
    }
}

/// What a successful poll answers, to two separate questions.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Wake {
    pub(in crate::live) disclosure_changed: bool,
    pub(in crate::live) overflow: bool,
    /// What no poll reported before. Pacing hears each movement here once.
    pub(crate) fresh: Moved,
    /// Every disclosed movement not yet delivered, `fresh` included.
    pub(crate) owed: Moved,
}
