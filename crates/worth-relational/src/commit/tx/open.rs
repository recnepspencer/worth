//! Opening a transaction and forking its unpublished settlement inputs.
use super::super::{record::Advance, rehearsal::Rehearsing};
use super::*;
use worth_authz::Audience;
use worth_exec::unbounded_budget;

impl Tx {
    pub(in crate::commit) fn open(
        schema: Schema,
        base: Arc<DbRoot>,
        branch: BranchId,
        actor: Option<Audience>,
        (transition, nonce): (Transition, u64),
        (session, pins): (Holder, &Arc<super::super::SnapshotPins>),
    ) -> Result<Self, Error> {
        let reference = *base.reference(branch)?;
        let pin = pins.retain(Some(reference.head), Some(base.clone()))?;
        Self::start(
            schema,
            base,
            (branch, reference),
            TxAuthority::opened(actor),
            (transition, Rehearsing::opened(nonce)),
            (session, pin),
        )
    }
    pub(in crate::commit) fn start(
        schema: Schema,
        base: Arc<DbRoot>,
        (branch, reference): (BranchId, BranchRef),
        authority: TxAuthority,
        (transition, rehearsing): (Transition, Rehearsing),
        (session, pin): (Holder, Arc<super::super::SnapshotPin>),
    ) -> Result<Self, Error> {
        let head = base.graph.get(reference.head)?;
        Ok(Self {
            schema,
            branch,
            reference,
            head_fence: HeadFence::Unset,
            authority,
            rows: Draft::new(head.snapshot.rows.clone()),
            imported: Default::default(),
            home: Draft::new(base.home_rows.clone()),
            catalog: Default::default(),
            grant_reads: Default::default(),
            indexes: head.snapshot.indexes.clone(),
            lease_deadline: None,
            effects: Vec::new(),
            kind: CommitKind::User,
            undo_group: reference.undo_group,
            advancing: Advancing {
                advance: Advance::UserCommit,
                merge_source: None,
                adopts: None,
            },
            stages: 0,
            field_conflict_checks: 0,
            answer_checks: Vec::new(),
            expectations: Vec::new(),
            probes: RefCell::default(),
            budget: unbounded_budget(),
            stop: None,
            preparation: None,
            postures: Vec::new(),
            held: (session, pin),
            transition,
            reconciles: false,
            audits: false,
            unfollowed: false,
            edges: std::collections::BTreeMap::new(),
            meta: None,
            governed: Governed::default(),
            delegated: Vec::new(),
            required: Vec::new(),
            observations: Default::default(),
            previewer: None,
            scope: AttemptScope::Canonical,
            disputes: Default::default(),
            blobs: Default::default(),
            rehearsing,
            created: Default::default(),
            ranked_births: Default::default(),
            base,
        })
    }

    pub(in crate::commit) fn settlement_overlay(&self, rows: Draft) -> Materializer {
        Materializer {
            schema: self.schema.clone(),
            base: self.base.clone(),
            branch: self.branch,
            reference: self.reference,
            authority: self.authority,
            transition: self.transition,
            rehearsing: self.rehearsing.clone(),
            held: (self.held.0.snapshot(), self.held.1.clone()),
            rows,
            home: self.home.fork(),
            indexes: self.indexes.clone(),
            created: self.created.clone(),
            ranked_births: self.ranked_births.clone(),
            advancing: self.advancing,
            previewer: self.previewer.clone(),
            imported: self.imported.clone(),
        }
    }
}

/// Immutable inputs shared by a settlement wave. A transaction itself
/// has private read evidence and cannot be shared between workers.
pub(in crate::commit) struct Materializer {
    schema: Schema,
    base: Arc<DbRoot>,
    branch: BranchId,
    reference: BranchRef,
    authority: TxAuthority,
    transition: Transition,
    rehearsing: Rehearsing,
    held: (Holder, Arc<super::super::SnapshotPin>),
    rows: Draft,
    home: Draft,
    indexes: IndexSet,
    created: std::collections::BTreeMap<(TableId, ScopeKey), u64>,
    ranked_births: std::collections::BTreeMap<(EntityId, SchemaAspectId), u64>,
    advancing: Advancing,
    previewer: Option<Observes>,
    imported: super::super::emissions::Remap,
}

impl Materializer {
    /// Share the pin and immutable roots, never the parent's evidence,
    /// effects, blob pins or publication rights.
    pub(in crate::commit) fn fork(&self) -> Result<Tx, Error> {
        let mut tx = Tx::start(
            self.schema.clone(),
            self.base.clone(),
            (self.branch, self.reference),
            self.authority,
            (self.transition, self.rehearsing.clone()),
            (self.held.0.snapshot(), self.held.1.clone()),
        )?;
        tx.rows = self.rows.fork();
        tx.home = self.home.fork();
        tx.indexes = self.indexes.clone();
        tx.created = self.created.clone();
        tx.ranked_births = self.ranked_births.clone();
        tx.advancing = self.advancing;
        tx.previewer = self.previewer.clone();
        tx.imported = self.imported.clone();
        Ok(tx)
    }
}

impl Tx {
    /// Carry an unspent action into a fresh merge attempt. Only home facts
    /// can have changed (typically votes). Revalidate every captured read
    /// before adopting it. Neither a staged spend nor a home edit transfers.
    pub fn resume_merge(&mut self, old: &Self) -> Result<(), Error> {
        if self.transition != Transition::ThreeWayMerge
            || !old.is_merging()
            || self.reference != old.reference
            || self.actor() != old.actor()
            || !old.effects.is_empty()
            || !old.delegated.is_empty()
            || old.undo_group != old.reference.undo_group
            || !old.home.changes()?.is_empty()
            || !old.base.authority_unchanged(&self.base, [self.branch])?
        {
            return Err(Error::MergePlanChanged);
        }
        super::super::fence::validate(old.home.reads(), &self.base.home_rows, false)?;
        old.catalog.hold(&self.base.branches)?;
        old.grant_reads.hold(&self.base)?;
        old.observations.check_fresh(
            || Ok(self.authority.write_actor().ok_or(Error::StalePlan)?.at()),
            old.lease_deadline,
        )?;
        self.carry(old)?;
        self.home.adopt(old.home.reads().clone());
        self.rows = old.rows.clone();
        self.indexes = old.indexes.clone();
        Ok(())
    }
    /// What an action staged and relied on beside its drafts, its indexes
    /// and what it spends. Refused, with no effect, where the operation
    /// itself cannot be [carried](Self::carry_operation).
    pub(in crate::commit) fn carry(&mut self, old: &Self) -> Result<(), Error> {
        self.carry_operation(old)?;
        self.inherit_observations(old);
        self.imported = old.imported.clone();
        self.catalog = old.catalog.clone();
        self.grant_reads = old.grant_reads.clone();
        self.lease_deadline = old.lease_deadline;
        self.kind = old.kind;
        self.answer_checks.clone_from(&old.answer_checks);
        self.expectations = old.expectations.clone();
        self.head_fence = old.head_fence;
        self.probes = old.probes.clone();
        if let Some(stop) = &old.stop {
            self.limit_settlement(old.budget, stop.clone());
        } else {
            self.set_budget(old.budget);
        }
        self.postures = old.postures.clone();
        self.reconciles = old.reconciles;
        self.unfollowed = old.unfollowed;
        self.edges = old.edges.clone();
        self.meta = old.meta.clone();
        self.governed = old.governed.clone();
        self.required = old.required.clone();
        self.blobs.pending = old.blobs.pending.clone();
        self.created = old.created.clone();
        self.ranked_births = old.ranked_births.clone();
        Ok(())
    }
}
