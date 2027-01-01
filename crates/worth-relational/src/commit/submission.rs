//! Engine state used to stage a Home operation and publish its submission.
use std::collections::BTreeSet;
use std::sync::Arc;
use worth_authz::{AbilityId, Audience, GateId, PublicationEdits};
use worth_id::{BranchId, CommitId, EntityId};
use worth_value::Timestamp;

use super::{CommitStage, DbRoot, Prepared, RootDelta, SnapshotPin, Tx};
use crate::constraints::Observes;
use crate::git::{BranchRef, CommitKind, Transfer};
use crate::lifecycle::{CommitOp, GatePass, Holder};
use crate::rows::{Draft, RowKey};
use crate::schema::AttemptScope;
use crate::{DerivedReport, Error, Schema};

impl Prepared {
    pub fn branch(&self) -> BranchId {
        self.branch
    }
    pub fn adopted(&self) -> Option<BranchId> {
        self.adopts.map(|(branch, _)| branch)
    }
    pub fn durable(&self) -> bool {
        self.seen.durability == crate::DurabilityPolicy::PowerLossDurable
    }
    pub fn delta(&self) -> Option<&RootDelta> {
        self.delta.as_ref()
    }
    pub fn effect_fences(&self) -> &[super::EffectFence] {
        &self.observations.validity.effects
    }
    pub fn gate_fence(&self) -> Option<&super::GateFence> {
        self.observations.validity.gates.as_deref()
    }
    pub fn has_deadline(&self) -> bool {
        self.observations.has_deadline()
    }
    pub fn unobserved(&self) -> bool {
        self.observations.is_empty()
    }
    pub fn check_fresh(
        &self,
        now: impl FnOnce() -> Result<Timestamp, Error>,
        lease: Option<Timestamp>,
    ) -> Result<Timestamp, Error> {
        self.observations.check_fresh(now, lease)
    }
    pub fn take_details(&mut self) -> (DerivedReport, Vec<CommitStage>) {
        (self.derived, std::mem::take(&mut self.stages))
    }
}

impl Tx {
    /// Starts the operation admitted by `pass` on the branch head.
    pub fn new<Op: CommitOp>(
        schema: Schema,
        base: Arc<DbRoot>,
        branch: BranchId,
        actor: Option<Audience>,
        (pass, nonce): (&GatePass<Op>, super::TxNonce),
        (session, pins): (Holder, &Arc<super::SnapshotPins>),
    ) -> Result<Self, Error> {
        Self::open(
            schema,
            base,
            branch,
            actor,
            (pass.transition(), nonce),
            (session, pins),
        )
    }
    pub fn schema(&self) -> &Schema {
        &self.schema
    }
    pub fn opening_root(&self) -> &Arc<DbRoot> {
        &self.base
    }
    pub fn opening_ref(&self) -> BranchRef {
        self.reference
    }
    pub fn snapshot_pin(&self) -> &Arc<SnapshotPin> {
        &self.held.1
    }
    pub fn lease_deadline(&self) -> Option<Timestamp> {
        self.lease_deadline
            .into_iter()
            .chain(self.rows.reads().valid_until)
            .min()
    }
    /// Seals the commit only strictly before `deadline`: the earliest
    /// deadline relied upon wins, judged under the writer lane.
    pub fn require_before(&mut self, deadline: Timestamp) {
        self.lease_deadline = crate::kernel::deadline_meet(
            self.lease_deadline.map(Timestamp::unix_micros),
            deadline.unix_micros(),
            None,
        )
        .map(Timestamp::from_unix_micros);
    }
    pub fn requires_clock(&self) -> bool {
        self.authority.requires_clock()
    }
    pub fn bind_transition(&mut self, observer: Audience) {
        self.authority = self.authority.observing(observer);
    }
    pub fn bind_schedule(&mut self, actor: Audience) {
        self.authority = super::tx::TxAuthority::Principal(actor);
    }
    pub fn schedule_draft(&mut self) -> &mut Draft {
        &mut self.home
    }
    pub fn has_class_grant(&mut self, schema: &Schema) -> Result<bool, Error> {
        Ok(crate::constraints::class_grant(schema, &mut self.home)?.is_some())
    }
    pub fn check_class_grants(&mut self, schema: &Schema) -> Result<(), Error> {
        crate::constraints::check_class_grants(schema, &mut self.home)
    }
    pub fn branch_draft(&self) -> &Draft {
        &self.rows
    }
    pub fn edit_draft(&mut self) -> &mut Draft {
        &mut self.rows
    }
    pub fn into_preview(self) -> Draft {
        self.rows
    }
    pub fn set_previewer(&mut self, observer: Option<Observes>) {
        self.previewer = observer;
    }
    /// States what its settlements are for. A commit needs no word.
    pub fn settle_as(&mut self, scope: AttemptScope) {
        self.scope = scope;
    }
    /// A frame of a gesture, and a preview held to one reader's sight, are
    /// what they are whatever its operation says.
    pub(super) fn settles_as(&self) -> AttemptScope {
        if self.scope != AttemptScope::Canonical {
            self.scope
        } else if self.previewer.is_some() {
            AttemptScope::MergePreview
        } else if self.reference.gesture_of.is_some() {
            AttemptScope::Gesture
        } else {
            AttemptScope::Canonical
        }
    }
    pub fn previewer(&self) -> Option<&Observes> {
        self.previewer.as_ref()
    }
    pub fn is_merging(&self) -> bool {
        self.advancing.merge_source.is_some()
    }
    pub fn record_movement(&mut self, kind: CommitKind) {
        self.kind = kind;
    }
    pub fn record_replay(&mut self, origin: CommitId) {
        self.governed.replayed_from = Some(origin);
    }
    pub fn record_landing(
        &mut self,
        from: CommitId,
        bases: Vec<CommitId>,
        edits: PublicationEdits,
    ) {
        self.governed.landing = Some((from, bases, edits));
        self.kind = CommitKind::Merge;
    }
    pub fn record_admission(
        &mut self,
        mover: Option<Audience>,
        approvers: Vec<EntityId>,
        bypassed: Vec<GateId>,
    ) {
        self.authority = self.authority.admitted(mover);
        self.governed.approvers = approvers;
        self.governed.bypassed = bypassed;
    }
    pub fn record_resolutions(
        &mut self,
        resolved: Vec<(RowKey, AbilityId)>,
        decided: BTreeSet<RowKey>,
    ) {
        self.governed.resolved = resolved;
        self.governed.decided = decided;
    }
    pub fn resolved(&self) -> &[(RowKey, AbilityId)] {
        &self.governed.resolved
    }
    pub fn decided(&self, key: &RowKey) -> bool {
        self.governed.decided.contains(key)
    }
    pub fn record_transfer(&mut self, transfer: Transfer) {
        self.governed.counters = Some(Box::new(transfer));
    }
    pub fn reclaim_landing(
        &mut self,
        writes: &[(RowKey, Option<crate::StoredCell>)],
    ) -> Result<(), Error> {
        self.follow_landed_links(writes)?;
        crate::constraints::reclaim_merged(
            &self.schema,
            &mut self.rows,
            writes,
            self.previewer.as_ref(),
        )
    }
}
