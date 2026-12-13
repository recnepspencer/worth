//! A relation epoch invalidates the cached decision. Only the rights that
//! contributed to this answer have to survive on the new head.
use super::{posture_of, ReadView};
use crate::{commit::DbRoot, Error};
use std::sync::Arc;
use worth_authz::{Rights, RowRef};
use worth_id::BranchId;

impl ReadView {
    pub(super) fn note_rights(&self, row: RowRef, needed: Rights) {
        if let Some(observed) = &self.observed {
            observed.require(self.branch, row, needed);
        }
    }

    pub(crate) fn answer_on(&self, branch: BranchId) -> Result<Self, Error> {
        let mut other = Self::at(
            self.schema.clone(),
            self.root.clone(),
            self.audience.on_branch(branch),
            None,
        )?;
        other.observed = self.observed.clone();
        Ok(other)
    }

    /// Start a separate answer on a long-lived pin. Clones made *within*
    /// that answer (parallel fields, query candidates) share its evidence.
    pub fn for_answer(self: &Arc<Self>) -> Arc<Self> {
        if self.observed.is_none() {
            return self.clone();
        }
        Arc::new(Self {
            observed: Some(Arc::default()),
            ..(**self).clone()
        })
    }

    pub(crate) fn still_disclosed(&self, root: &Arc<DbRoot>) -> Result<bool, Error> {
        let Some(observed) = &self.observed else {
            return Ok(false);
        };
        if self.posture()? != posture_of(root, self.schema.policy(), self.audience, &self.head)? {
            return Ok(false);
        }
        let mut current = Self::at(self.schema.clone(), root.clone(), self.audience, None)?;
        current.observed = None;
        current.disclose(|access| Ok(observed.still_allowed(access)?))
    }
}
