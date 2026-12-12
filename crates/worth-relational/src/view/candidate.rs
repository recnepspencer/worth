//! A private snapshot of a proposed movement. It has a distinct identity
//! for memoization, but is never inserted into history or a branch ref.
use super::ReadView;
use crate::git::{commit_id, CommitKind, CommitNode, Snapshot};
use crate::pages::Spilled;
use crate::Error;
use std::sync::Arc;
use worth_id::CommitId;

impl ReadView {
    pub(crate) fn over_candidate(
        mut self,
        snapshot: Snapshot,
        source: CommitId,
        plan: &[u8],
    ) -> Self {
        let head = &self.head;
        let parents = vec![head.id, source];
        let id = commit_id(&parents, head.clock, plan);
        self.selected = Arc::new(CommitNode {
            id,
            parents,
            snapshot,
            branch: self.branch,
            kind: CommitKind::Merge,
            clock: head.clock,
            ordinal: head.ordinal,
            generation: head.generation,
            undo_group: head.undo_group,
            writes: Spilled::new(Vec::new()),
            effects: Vec::new(),
            reconciled: head.reconciled,
            relation_epoch: id,
            meta: Default::default(),
        });
        self
    }

    /// A candidate stays readable only on the same publication, under both
    /// branches' original authority windows. Never refresh it as a real commit.
    pub fn is_candidate(&self) -> bool {
        self.candidate_source.is_some()
    }

    pub fn candidate_current(&self, current: &ReadView) -> Result<bool, Error> {
        let Some(source) = self.candidate_source else {
            return Ok(false);
        };
        if !Arc::ptr_eq(&self.root, &current.root)
            || self.branch != current.branch
            || self.audience.as_of(current.audience.at()) != current.audience
            || self.posture()? != current.posture()?
        {
            return Ok(false);
        }
        let reader =
            super::Reader::new(self.audience.principal()).for_purpose(self.audience.purpose());
        let at = |time| {
            Self::at(
                self.schema.clone(),
                self.root.clone(),
                reader.on(source, time),
                None,
            )
        };
        Ok(at(self.audience.at())?.posture()? == at(current.audience.at())?.posture()?)
    }

    pub(crate) fn pin_candidate(&self, current: &ReadView) -> Result<Self, Error> {
        if !self.candidate_current(current)? {
            return Err(Error::MergePlanChanged);
        }
        let mut view = self.clone();
        view.held = current.held.clone();
        view.access = current.access.clone();
        Ok(view)
    }
}
