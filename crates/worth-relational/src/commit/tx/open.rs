//! Opening a transaction and forking its unpublished settlement inputs.
use super::super::{record::Advance, settle::Settlement, Rehearsal};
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
            actor,
            (transition, nonce),
            (session, pin),
        )
    }
    pub(in crate::commit) fn start(
        schema: Schema,
        base: Arc<DbRoot>,
        (branch, reference): (BranchId, BranchRef),
        actor: Option<Audience>,
        (transition, nonce): (Transition, u64),
        (session, pin): (Holder, Arc<super::super::SnapshotPin>),
    ) -> Result<Self, Error> {
        let head = base.graph.get(reference.head)?;
        Ok(Self {
            schema,
            branch,
            reference,
            head_fence: HeadFence::Unset,
            authority: TxAuthority::opened(actor),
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
            expectations: Vec::new(),
            probes: RefCell::default(),
            budget: unbounded_budget(),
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
            blobs: Default::default(),
            nonce,
            created: Default::default(),
            ranked_births: Default::default(),
            rehearsal: None,
            base,
        })
    }
    /// Only materialization runs here. Share the pin and immutable roots,
    /// never the parent's evidence, effects, blob pins or publication rights.
    pub(in crate::commit) fn settlement_overlay(&self, prefix: &RowSpace) -> Result<Self, Error> {
        let mut tx = Self::start(
            self.schema.clone(),
            self.base.clone(),
            (self.branch, self.reference),
            None,
            (self.transition, self.nonce),
            (self.held.0.snapshot(), self.held.1.clone()),
        )?;
        tx.authority = self.authority;
        tx.rows = self.rows.over_prefix(prefix);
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
        self.home.adopt(old.home.reads().clone());
        self.rows = old.rows.clone();
        self.indexes = old.indexes.clone();
        self.carry(old);
        Ok(())
    }
    /// What an action staged and relied on beside its drafts, its indexes
    /// and what it spends.
    pub(in crate::commit) fn carry(&mut self, old: &Self) {
        self.inherit_observations(old);
        self.nonce = old.nonce;
        self.imported = old.imported.clone();
        self.catalog = old.catalog.clone();
        self.grant_reads = old.grant_reads.clone();
        self.lease_deadline = old.lease_deadline;
        self.kind = old.kind;
        self.advancing = old.advancing;
        self.expectations = old.expectations.clone();
        self.head_fence = old.head_fence;
        self.probes = old.probes.clone();
        self.budget = old.budget;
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
        self.rehearsal = (old.rehearsal.clone()).filter(|earlier| earlier.continues(self));
    }
    /// Offers this transaction what an earlier draft of it settled. Refused,
    /// with no effect, unless both were begun in one open home, on one head
    /// and for one operation, or if this transaction has already minted rows
    /// under a nonce the settlement does not share.
    pub fn offer(&mut self, rehearsal: Rehearsal) -> bool {
        let fresh = self.created.is_empty() && self.ranked_births.is_empty();
        let offered = (fresh || self.nonce == rehearsal.nonce) && rehearsal.continues(self);
        if offered {
            self.nonce = rehearsal.nonce;
            self.rehearsal = Some(rehearsal);
        }
        offered
    }
    /// What settling this transaction unsealed worked out.
    pub fn rehearsal(&self) -> Option<&Rehearsal> {
        self.rehearsal.as_ref()
    }
    pub(in crate::commit) fn rehearsed(&mut self, settlement: Settlement) {
        self.rehearsal = Some(Rehearsal::of(self, settlement));
    }
    pub(in crate::commit) fn nonce(&self) -> u64 {
        self.nonce
    }
}
