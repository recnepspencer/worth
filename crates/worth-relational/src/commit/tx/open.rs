//! Opening a transaction and forking its unpublished settlement inputs.
use super::super::record::Advance;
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

    fn start(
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
