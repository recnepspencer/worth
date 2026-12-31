use super::{Arc, Cached, CommitId, DirectDisclosure, Settled};

/// What the answers one recipe was given add to its own.
pub(in crate::read::answers) struct Children {
    closure: DirectDisclosure,
    pub(in crate::read::answers::engine) covered: bool,
}

impl Default for Children {
    fn default() -> Self {
        Self {
            closure: DirectDisclosure::default(),
            covered: true,
        }
    }
}

impl Children {
    pub(in crate::read::answers::engine) fn include(&mut self, child: &Cached) {
        (self.closure.witnesses).extend(child.witnesses.iter().cloned());
        (self.closure.deadlines).extend(child.deadline_sources.iter().cloned());
    }

    pub(in crate::read::answers::engine) fn settled(&mut self, child: &Settled) {
        self.covered &= child.covered;
        self.include(&child.cached);
    }

    pub(in crate::read::answers::engine) fn add_to(mut self, cached: &mut Cached) {
        Arc::make_mut(&mut cached.witnesses).append(&mut self.closure.witnesses);
        Arc::make_mut(&mut cached.deadline_sources).append(&mut self.closure.deadlines);
    }

    /// `old` as it answers at `commit`, resting on these answers in place of
    /// the ones it was given before.
    pub(in crate::read::answers) fn under(self, old: &Cached, commit: CommitId) -> Cached {
        let mut cached = old.at(commit);
        if let Some(direct) = &cached.direct {
            cached.witnesses = Arc::new(direct.witnesses.clone());
            cached.deadline_sources = Arc::new(direct.deadlines.clone());
        }
        self.add_to(&mut cached);
        cached
    }
}
