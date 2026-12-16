//! A relation epoch invalidates the cached decision. Only the rights that
//! contributed to this answer have to survive on the new head.
use super::{posture_of, ReadView};
use crate::{commit::DbRoot, Error};
use std::sync::Arc;
use worth_authz::{Rights, RowRef};
use worth_id::{BranchId, EntityId};
use worth_value::Value;

impl ReadView {
    pub(super) fn note_rights(&self, row: RowRef, needed: Rights) {
        if let Some(observed) = &self.observed {
            observed.require(self.branch, row, needed);
        }
    }

    /// Every branch of the root this view reads.
    pub fn branches(&self) -> impl Iterator<Item = BranchId> + '_ {
        self.root.branches.keys().copied()
    }

    /// The fields of global record `record` on this view's own root, so a
    /// join with it needs no second pin. Undisclosed, as home records are.
    pub fn home_record(&self, record: EntityId) -> Result<Option<Vec<Value>>, Error> {
        let key = crate::commit::record_key(record);
        Ok(self
            .root
            .home_rows
            .get(&key)?
            .map(|row| row.cell().materialize(self.root.home_rows.pages()))
            .transpose()?
            .map(|fields| fields.to_vec()))
    }

    /// The fields of program record `key` of `space` on this view's own
    /// root, as [`Self::home_record`] reads it; a row stored under other
    /// key bytes is corruption.
    pub fn keyed_record(&self, space: &str, key: &[u8]) -> Result<Option<Vec<Value>>, Error> {
        let row = self.home_record(crate::commit::record_id(space, key))?;
        crate::commit::keyed_fields(row, key)
    }

    /// Whether `digest` is spent in program nonce `space` on this view's
    /// own root.
    pub fn program_nonce_spent(&self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        let key = crate::constraints::program_nonce_key(space, digest);
        Ok(self.root.home_rows.get(&key)?.is_some())
    }

    pub fn answer_on(&self, branch: BranchId) -> Result<Self, Error> {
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
            ..self.share()
        })
    }

    pub fn still_disclosed(&self, root: &Arc<DbRoot>) -> Result<bool, Error> {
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
