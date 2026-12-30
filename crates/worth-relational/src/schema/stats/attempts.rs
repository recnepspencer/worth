//! What settlements did to one declaration, apart by what each settled for.

/// What a settlement was for. Only [`Canonical`](Self::Canonical) lands
/// what it worked out in a commit of its own.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AttemptScope {
    /// A commit on a branch.
    Canonical,
    /// A commit prepared for its author to look at first.
    CommitPreview,
    /// A merge, adoption or replay weighed before it is made.
    MergePreview,
    /// One frame of an open gesture.
    Gesture,
    /// A private copy the platform settles for itself, as when it tries a
    /// choice or reads history.
    Rehearsal,
}

/// Counts of one [`AttemptScope`].
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AttemptStats {
    /// Callbacks that completed, whatever they answered.
    pub executions: u64,
    /// Of those, the ones that answered with their own refusal.
    pub declined: u64,
    /// Of those, the ones whose settlement was then refused or stopped.
    pub discarded: u64,
    /// Callbacks ended by the stop that ended their settlement. How far
    /// callbacks ran ahead can move this to a later subject.
    pub stopped: u64,
    /// Callbacks to run again, because an output they read was not ready.
    pub retries: u64,
    /// Settled outputs equal to the ones they would replace.
    pub equal_outputs: u64,
    /// Answers taken up from an earlier attempt without running a callback.
    pub replays: u64,
}

/// [`AttemptStats`] of every scope.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Attempts {
    pub canonical: AttemptStats,
    pub commit_preview: AttemptStats,
    pub merge_preview: AttemptStats,
    pub gesture: AttemptStats,
    pub rehearsal: AttemptStats,
}

impl AttemptStats {
    /// Each count less the one in `before`; `None` if any went down.
    fn since(self, before: Self) -> Option<Self> {
        Some(Self {
            executions: self.executions.checked_sub(before.executions)?,
            declined: self.declined.checked_sub(before.declined)?,
            discarded: self.discarded.checked_sub(before.discarded)?,
            stopped: self.stopped.checked_sub(before.stopped)?,
            retries: self.retries.checked_sub(before.retries)?,
            equal_outputs: self.equal_outputs.checked_sub(before.equal_outputs)?,
            replays: self.replays.checked_sub(before.replays)?,
        })
    }
}

impl Attempts {
    /// Counters for one purpose of settlement.
    pub fn of(&mut self, scope: AttemptScope) -> &mut AttemptStats {
        match scope {
            AttemptScope::Canonical => &mut self.canonical,
            AttemptScope::CommitPreview => &mut self.commit_preview,
            AttemptScope::MergePreview => &mut self.merge_preview,
            AttemptScope::Gesture => &mut self.gesture,
            AttemptScope::Rehearsal => &mut self.rehearsal,
        }
    }

    /// Callbacks completed for anything but a commit.
    pub fn preview_executions(&self) -> u64 {
        [
            self.commit_preview,
            self.merge_preview,
            self.gesture,
            self.rehearsal,
        ]
        .iter()
        .fold(0, |sum, scope| sum.saturating_add(scope.executions))
    }

    /// Each count less the one in `before`; `None` if any went down.
    pub fn since(self, before: Self) -> Option<Self> {
        Some(Self {
            canonical: self.canonical.since(before.canonical)?,
            commit_preview: self.commit_preview.since(before.commit_preview)?,
            merge_preview: self.merge_preview.since(before.merge_preview)?,
            gesture: self.gesture.since(before.gesture)?,
            rehearsal: self.rehearsal.since(before.rehearsal)?,
        })
    }
}
