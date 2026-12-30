//! A relation epoch invalidates the cached decision. Only the rights that
//! contributed to this answer have to survive on the new head.
use super::{posture_of, ReadView};
use crate::{commit::DbRoot, Error};
use std::sync::Arc;
use worth_authz::{Disclosure, Rights, RowRef};
use worth_id::{BranchId, EntityId, ScopeKey};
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

    /// The fields of keyed record `key` of `space` on this view's own root,
    /// treating an expired record as absent at this view's audience clock.
    pub fn keyed_record(&self, space: &str, key: &[u8]) -> Result<Option<Vec<Value>>, Error> {
        let row_key = crate::rows::keyed_record_key(space, key);
        let row = self
            .root
            .home_rows
            .get(&row_key)?
            .map(|row| row.cell().materialize(self.root.home_rows.pages()))
            .transpose()?
            .map(|fields| fields.to_vec());
        crate::rows::keyed_fields_at(row, key, self.audience.at())
    }

    /// Whether `digest` is spent in program nonce `space` on this view's
    /// own root.
    pub fn program_nonce_spent(&self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        let key = crate::constraints::program_nonce_key(space, digest);
        Ok(self.root.home_rows.get(&key)?.is_some())
    }

    pub fn branch_protection(&self) -> Result<worth_authz::BranchProtection, Error> {
        Ok(self
            .schema
            .enforced(self.root.protection(self.audience.branch())?))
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
        Arc::new(self.separate_answer())
    }

    pub(super) fn separate_answer(&self) -> Self {
        Self {
            observed: self.observed.as_ref().map(|_| Arc::default()),
            ..self.share()
        }
    }

    /// A hidden crossing may make validation reread visible partners.
    /// Keep all release evidence and physical work, but never count these
    /// internal reads as rows handed to the audience.
    pub(crate) fn for_validation(&self) -> Self {
        Self {
            disclosed: Arc::default(),
            deadlines: None,
            deadline_sources: None,
            ..self.share()
        }
    }

    pub fn still_disclosed(&self, root: &Arc<DbRoot>) -> Result<bool, Error> {
        let Some(observed) = &self.observed else {
            return Ok(false);
        };
        if self.posture()? != posture_of(root, self.schema.policy(), self.audience, &self.head)? {
            return Ok(false);
        }
        self.judge_at(root, |access| Ok(observed.still_allowed(access)?))
    }

    /// Whether the audience may still read every witness of the settled
    /// rows this view disclosed, each where `root` places it. A witness can
    /// move without its audience's posture moving, so an equal posture
    /// never answers this.
    pub fn witnesses_still_disclosed(&self, root: &Arc<DbRoot>) -> Result<bool, Error> {
        // A view that keeps no evidence is of a schema that settles none.
        let Some(observed) = &self.observed else {
            return Ok(true);
        };
        if observed.witnesses(self.branch).is_empty() {
            return Ok(true);
        }
        self.judge_at(root, |access| Ok(observed.witnesses_still_allowed(access)?))
    }

    fn judge_at(
        &self,
        root: &Arc<DbRoot>,
        judge: impl FnOnce(&Disclosure<'_>) -> Result<bool, Error>,
    ) -> Result<bool, Error> {
        let mut current = Self::at(self.schema.clone(), root.clone(), self.audience, None)?;
        current.observed = None;
        current.disclose(judge)
    }

    /// The witnesses this answer relied on: see [`Self::rely_on_witnesses`].
    pub fn witnesses_read(&self) -> Vec<(EntityId, ScopeKey, Rights)> {
        let observed = self.observed.as_ref();
        observed.map_or_else(Vec::new, |reads| reads.witnesses(self.branch))
    }

    /// Additional positive decisions for a durable, cross-reader answer.
    pub fn answer_rows(&self) -> Option<Vec<(EntityId, ScopeKey, Rights)>> {
        self.observed.as_ref()?.answer_rows(self.branch)
    }

    /// Makes this answer rely on what an earlier one read of its witnesses.
    /// False when this audience may no longer read one of them.
    pub fn rely_on_witnesses(
        &self,
        read: impl IntoIterator<Item = (EntityId, ScopeKey, Rights)>,
    ) -> Result<bool, Error> {
        self.disclose(|access| {
            for (witness, last, needed) in read {
                if !access.rely_on_witness(witness, last, needed)? {
                    return Ok(false);
                }
            }
            Ok(true)
        })
    }

    /// Whether the head can hide a settled row of an older commit.
    pub fn settles_rows(&self) -> bool {
        self.schema.has_witnessed_rows()
    }

    /// Whether this view may still answer on `root` under an unchanged
    /// posture. Moving a witness changes no posture, so with settled rows
    /// in the schema the view must be fenced by that very head.
    pub fn fenced_by(&self, root: &DbRoot) -> Result<bool, Error> {
        Ok(!self.schema.has_witnessed_rows() || root.reference(self.branch)?.head == self.head.id)
    }
}
