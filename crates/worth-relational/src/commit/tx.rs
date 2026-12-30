//! An action's transaction: entity, aspect and relation writes into a copy-on-write candidate of
//! one branch head, read-tracked, off the writer lock. Dropping it is the rollback.

use super::{
    expect::{Expectation, HeadFence},
    feed::finish_candidate_indexes,
    governed::Governed,
    probes::{IndexProbe, IndexQuery},
    root::DbRoot,
    seal::Advancing,
    tx_stored::stored_cell,
};
use crate::schema::AttemptScope;
use crate::{
    constraints::{check_shape, reclaim, sync_isolated_refs, sync_noncanonical, Facts, Observes},
    effects::EffectIntent,
    git::{BranchRef, CommitKind, CommitMeta, Snapshot, MAX_COMMIT_SUMMARY},
    indexes::IndexSet,
    lifecycle::{Holder, Transition},
    naming::PostureCheck,
    regions::Lane,
    rows::{
        aspect_key, locate, require, Committed, DirectoryRow, Draft, RowChange, RowKey, RowSpace,
        Scope, RESERVED_CLUSTERS,
    },
    schema::Schema,
    Error,
};
use std::{cell::RefCell, sync::Arc};
use worth_authz::Ability;
use worth_exec::{CancellationToken, ExecutionBudget, Work};
use worth_id::{BranchId, Derivation, Domain, EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_ptree::Aabb;
use worth_value::Value;

/// The reading owner captures its routes. Seal supplies the final snapshot.
type AnswerCheck = Arc<dyn Fn(&Tx, &Snapshot, &Work) -> Result<(), Error> + Send + Sync>;

/// One action's pending writes to one branch (and to home rows).
pub struct Tx {
    pub(crate) schema: Schema,
    pub(crate) base: Arc<DbRoot>,
    pub(crate) branch: BranchId,
    pub(crate) reference: BranchRef,
    pub(super) head_fence: HeadFence,
    /// Whom it acts, discloses or is accounted for as.
    pub(crate) authority: TxAuthority,
    pub(crate) rows: Draft,
    /// Source identities by exact writer key while re-settling merged intent.
    pub(crate) imported: super::emissions::Remap,
    pub(crate) home: Draft,
    /// Branches its governance relied on, checked again at the fence.
    pub(crate) catalog: super::catalog_reads::CatalogReads,
    pub(super) grant_reads: super::tx_governance::GrantReads,
    pub(crate) indexes: IndexSet,
    /// Earliest deadline relied upon by a lease acquisition or renewal, or
    /// required by [`Tx::require_before`].
    pub(crate) lease_deadline: Option<worth_value::Timestamp>,
    pub(crate) effects: Vec<EffectIntent>,
    pub(crate) kind: CommitKind,
    pub(crate) undo_group: u64,
    pub(crate) advancing: Advancing,
    pub(crate) stages: usize,
    pub(super) field_conflict_checks: usize,
    /// Preconditions on the head this action read.
    pub(crate) answer_checks: Vec<AnswerCheck>,
    pub(crate) expectations: Vec<Expectation>,
    /// Index predicates this action ran, re-run at the fence.
    pub(super) probes: RefCell<Vec<IndexProbe>>,
    /// What settling this action's derived outputs may spend.
    pub(crate) budget: ExecutionBudget,
    pub(super) stop: Option<CancellationToken>,
    /// Merge choices and reconciliation spend from the same request as seal.
    pub(super) preparation: Option<Box<Work>>,
    /// Lineage postures its naming operations declared, checked at seal.
    pub(crate) postures: Vec<PostureCheck>,
    /// The session and snapshot retained through publication.
    pub(crate) held: (Holder, Arc<super::SnapshotPin>),
    /// The opening operation fixes which transition laws apply.
    pub(super) transition: Transition,
    /// Every row rule of the program was checked over the whole branch:
    /// the commit stamps the program's rule set even with no writes.
    pub(super) reconciles: bool,
    /// It records an audit: it commits on its branch even with no row
    /// writes, so the audit is in its history and no rewind passes it.
    pub(crate) audits: bool,
    /// An identified relation's endpoints were written since its half edges were last settled.
    pub(crate) unfollowed: bool,
    /// Who wrote each edge half this transaction wrote: itself, or an erase.
    pub(crate) edges: std::collections::BTreeMap<RowKey, super::tx_graph::EdgeOrigin>,
    /// The front door's account of the commit this transaction makes.
    pub(crate) meta: Option<CommitMeta>,
    /// What the target's policy decided and the merge or replay recorded.
    pub(crate) governed: Governed,
    /// The governance changes made on the actor's own authority.
    pub(crate) delegated: Vec<super::DelegatedChange>,
    /// Abilities the actor must hold on visible rows when the commit seals.
    pub(crate) required: Vec<(Ability, EntityId)>,
    pub(crate) observations: super::Observations,
    /// A merge preview's reader: only what it observes refuses (S8).
    pub(crate) previewer: Option<Observes>,
    /// What its operation says it settles for.
    pub(super) scope: AttemptScope,
    pub(super) disputes: super::disputes::Disputes,
    pub(super) blobs: super::blobs::Attachments,
    /// Its nonce distinguishes transactions prepared on the same head.
    pub(super) rehearsing: super::rehearsal::Rehearsing,
    pub(super) created: std::collections::BTreeMap<(TableId, ScopeKey), u64>,
    /// Per-writer ordinals survive a second settlement while sealing.
    pub(super) ranked_births: std::collections::BTreeMap<(EntityId, SchemaAspectId), u64>,
}

mod authority;
mod open;

pub(crate) use authority::TxAuthority;

impl Tx {
    pub fn branch(&self) -> BranchId {
        self.branch
    }
    /// The principal this transaction acts as: the one its session was begun for, or the definer
    /// a schedule firing runs as; `None` when unauthenticated.
    pub fn actor(&self) -> Option<EntityId> {
        self.authority
            .write_actor()
            .map(|audience| audience.principal())
    }
    /// Records `meta` as the account of the commit this transaction makes; a later note replaces
    /// it. Refused when its summary is longer than [`MAX_COMMIT_SUMMARY`] bytes. A transaction
    /// that writes nothing makes no commit, so its note is dropped with it.
    pub fn note(&mut self, meta: CommitMeta) -> Result<(), Error> {
        if meta.summary.len() > MAX_COMMIT_SUMMARY {
            return Err(Error::Schema("a commit summary is at most 4096 bytes"));
        }
        self.meta = Some(meta);
        Ok(())
    }
    /// Enqueues an outbound effect; it becomes `Pending` in the same commit
    /// and is dispatched only after that commit is durable.
    pub fn enqueue_effect(&mut self, intent: EffectIntent) {
        self.effects.push(intent);
    }
    /// Records `audit` in the effect ledger, delivered as it lands.
    pub fn audit(&mut self, audit: EffectIntent) {
        self.audits = true;
        self.effects.push(audit);
    }
    /// Bounds what settling this action's derived outputs may spend. A settlement that passes it
    /// refuses the commit with an execution stop ([`Error::stop`]), never a producer refusal.
    pub fn set_budget(&mut self, budget: ExecutionBudget) {
        self.budget = self.budget.narrow(budget);
    }

    /// Limit every remaining preparation stage through WAL admission.
    /// Composed actions may tighten but never withdraw a prior limit.
    pub fn limit_settlement(&mut self, budget: ExecutionBudget, stop: CancellationToken) {
        self.set_budget(budget);
        self.stop = Some(match &self.stop {
            Some(previous) => previous.or(stop),
            None => stop,
        });
    }
    /// Joins this commit to undo group `group` (0 for its own group): an
    /// undo rewinds a whole run of commits that share a non-zero group.
    pub fn set_undo_group(&mut self, group: u64) {
        self.undo_group = group;
    }
    /// What distinguishes this transaction from others prepared on the
    /// same head: its branch's head and clock, and its nonce.
    pub fn distinction(&self) -> Vec<u8> {
        let mut bytes = self.reference.head.to_bytes().to_vec();
        bytes.extend(self.reference.clock.to_le_bytes());
        bytes.extend(self.nonce().to_le_bytes());
        bytes
    }
    pub fn create(
        &mut self,
        table: TableId,
        cluster: u64,
        scope: ScopeKey,
    ) -> Result<EntityId, Error> {
        let entity = self.mint(table, scope);
        self.insert(entity, cluster, scope)?;
        Ok(entity)
    }
    /// Give each table and disclosure scope its own randomly located run.
    /// Interleaved births elsewhere cannot move this counter. Shuffle the
    /// offsets so handles expose neither a sequence number nor short gaps.
    pub(super) fn mint(&mut self, table: TableId, scope: ScopeKey) -> EntityId {
        let next = self.created.entry((table, scope)).or_default();
        let ordinal = *next;
        *next += 1;
        let seed = Derivation::new(Domain::Slot)
            .fixed(b"scoped-birth")
            .u64(self.branch.get())
            .u64(self.reference.clock)
            .u64(self.nonce())
            .u64(scope.get())
            .fixed(&table.get().to_le_bytes())
            .u64(ordinal >> 48);
        // Two invertible updates permute 48 bits without birthday
        // collisions within a run. Translation modulo 2^63 keeps keyed
        // handles disjoint and gives every run a full-width random start.
        const MASK: u64 = (1 << 24) - 1;
        let low = ordinal & MASK;
        let high = ((ordinal >> 24) ^ seed.clone().u64(0).u64(low).word()) & MASK;
        let low = low ^ (seed.clone().u64(1).u64(high).word() & MASK);
        let slot = (seed.slot() + (high << 24 | low)) & (u64::MAX >> 1);
        // In a typed key's disclosure class only fresh authored births
        // carry life. Caller-keyed and owner-relative handles use zero.
        EntityId::new(table, slot, u32::from(self.schema.key_origin_table(table)))
    }
    /// A ranked child may itself be a callback subject. Its identity has
    /// to be known before other ranks reveal how many rows they emit.
    pub(super) fn mint_ranked(
        &mut self,
        table: TableId,
        subject: EntityId,
        output: SchemaAspectId,
    ) -> EntityId {
        let writer = (subject, output);
        let ordinal = self.ranked_births.get(&writer).copied().unwrap_or_default();
        let slot = Derivation::new(Domain::Slot)
            .fixed(b"ranked-subject")
            .u64(self.branch.get())
            .fixed(&self.distinction())
            .fixed(&subject.to_le_bytes())
            .fixed(&output.get().to_le_bytes())
            .u64(ordinal)
            .slot();
        self.ranked_births.insert(writer, ordinal + 1);
        EntityId::new(table, slot, 0)
    }
    /// Inserts an entity with a caller-chosen identity.
    pub fn insert(&mut self, entity: EntityId, cluster: u64, scope: ScopeKey) -> Result<(), Error> {
        self.schema.require_authored(entity.table())?;
        if self.schema.authored_witnesses(entity.table()) || scope == ScopeKey::WITNESSED {
            return Err(Error::Schema(
                "witnessed rows require an action and witnesses",
            ));
        }
        if cluster >= RESERVED_CLUSTERS {
            return Err(Error::ReservedCluster(cluster));
        }
        if !self.schema.has_table(entity.table()) {
            return Err(Error::UnknownTable(entity.table()));
        }
        if locate(&mut self.rows, entity)?.is_some() {
            return Err(Error::Schema("the entity already exists on this branch"));
        }
        let placement = DirectoryRow { cluster, scope };
        sync_noncanonical(&self.schema, &mut self.rows, entity, None, Some(placement))?;
        self.rows.place(entity, None, placement)
    }
    /// How many rows `cluster` holds as this action sees it, answered from
    /// the tree's range summary in O(log N). The read is tracked as a range,
    /// so any concurrent write into the cluster refuses this commit.
    pub fn cluster_rows(&mut self, cluster: u64) -> Result<u64, Error> {
        if cluster >= RESERVED_CLUSTERS {
            return Err(Error::ReservedCluster(cluster));
        }
        self.rows
            .count(&RowKey::cluster_range(Scope::Branch, cluster))
    }
    /// Whether `entity` exists on the branch as this action sees it.
    pub fn exists(&mut self, entity: EntityId) -> Result<bool, Error> {
        Ok(locate(&mut self.rows, entity)?.is_some())
    }
    /// Writes `aspect` of `entity`.
    pub(super) fn put_cell(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
        fields: Vec<Value>,
    ) -> Result<(), Error> {
        self.schema.authored(aspect)?;
        let after = stored_cell(&self.schema, aspect, fields)?;
        check_shape(&self.schema, entity, aspect, &after)?;
        let placement = require(&mut self.rows, entity)?;
        let key = aspect_key(placement, entity, aspect);
        let before = self.rows.get(&key)?;
        reclaim(
            &self.schema,
            &mut self.rows,
            entity,
            placement,
            aspect,
            (before.as_ref(), Some(&after)),
        )?;
        sync_isolated_refs(
            &self.schema,
            &mut self.rows,
            entity,
            aspect,
            (before.as_ref(), Some(&after)),
        )?;
        self.follow_bound_field(entity, aspect, Some(&after))?;
        self.note_endpoints(aspect);
        self.rows.put(key, after)
    }
    /// Reads `aspect` of `entity` as this action sees it.
    pub fn get(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
    ) -> Result<Option<Vec<Value>>, Error> {
        if self.schema.measured(aspect) {
            return Err(Error::UnknownAspect(aspect));
        }
        self.rows.aspect_cell(entity, aspect)
    }
    /// Removes `aspect` from `entity`.
    pub fn remove(&mut self, entity: EntityId, aspect: SchemaAspectId) -> Result<(), Error> {
        self.schema.authored(aspect)?;
        let placement = require(&mut self.rows, entity)?;
        let key = aspect_key(placement, entity, aspect);
        let before = self.rows.get(&key)?;
        reclaim(
            &self.schema,
            &mut self.rows,
            entity,
            placement,
            aspect,
            (before.as_ref(), None),
        )?;
        sync_isolated_refs(
            &self.schema,
            &mut self.rows,
            entity,
            aspect,
            (before.as_ref(), None),
        )?;
        self.follow_bound_field(entity, aspect, None)?;
        self.note_endpoints(aspect);
        self.rows.delete(key)
    }
    /// Entities of the spatial `aspect` whose box meets `query`, including
    /// this action's own uncommitted writes. The query is recorded, empty
    /// answer or not, and re-run against the head the commit lands on.
    pub fn spatial(&self, aspect: SchemaAspectId, query: &Aabb) -> Result<Vec<EntityId>, Error> {
        let query = IndexQuery::Spatial(*query);
        let lane = Lane::Global(aspect);
        let seen = self.indexes.answer(&self.schema, &query, lane)?;
        self.probes.borrow_mut().push(IndexProbe::Selection {
            audience: None,
            lane,
            query: query.clone(),
            seen,
        });
        self.candidate(None)?
            .indexes
            .answer(&self.schema, &query, lane)
    }
    /// Share the graph's final row tree and probeable indexes when this
    /// transaction's phased changes match; feed only post-settlement diffs.
    pub fn candidate(
        &self,
        materialized: Option<(Arc<Vec<RowChange>>, RowSpace, Option<IndexSet>)>,
    ) -> Result<Snapshot, Error> {
        let changes = self.rows.changes()?;
        let (rows, settled_indexes) = match materialized {
            Some((applied, rows, indexes))
                if Arc::ptr_eq(&applied, &changes) || applied == changes =>
            {
                let settled = indexes.map(|idx| (applied, rows.clone(), idx));
                (rows, settled)
            }
            Some((applied, applied_rows, indexes)) => {
                let rows = self.candidate_rows(&changes)?;
                let settled = indexes.map(|idx| (applied, applied_rows, idx));
                (rows, settled)
            }
            None => (self.candidate_rows(&changes)?, None),
        };
        let indexes = finish_candidate_indexes(
            &self.schema,
            &self.indexes,
            self.rows.base(),
            &rows,
            &changes,
            settled_indexes,
        )?;
        Ok(Snapshot {
            rows,
            indexes,
            derived: None,
            gesture: None,
            derived_meta: None,
            sealed_changes: Some(changes),
        })
    }
    pub(super) fn candidate_rows(&self, changes: &[RowChange]) -> Result<RowSpace, Error> {
        let mut rows = self.rows.base().clone();
        rows.apply_phased(changes, self.commit_clock()?)?;
        Ok(rows)
    }
    /// Runs one stage of an ordered batch: `stage` writes, then every law
    /// its writes can affect is checked under `work`. A refusal names the stage; the
    /// caller drops the transaction to roll back all stages at once.
    pub fn stage(
        &mut self,
        work: &worth_exec::Work,
        stage: impl FnOnce(&mut Self) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let index = self.stages;
        self.stages += 1;
        let checked = stage(self).and_then(|()| {
            self.follow_written_edges()?;
            super::topological::settle_topological_ranks(self)?;
            self.check(work)
        });
        checked.map_err(|cause| Error::Stage {
            stage: index,
            cause: Box::new(cause),
        })
    }
    /// Runs `decide` over authorization facts as committed when this action began, never its own
    /// writes, so an edge or grant it adds or removes cannot authorize it. The reads go through
    /// its tracked drafts, so the writer fence re-proves every fact it relied on; refused when a
    /// fact failed to load.
    pub fn with_facts<R>(
        &mut self,
        decide: impl FnOnce(&Facts<'_, Committed<'_>, Committed<'_>>) -> R,
    ) -> Result<R, Error> {
        super::authorized::committed_facts(&mut self.home, &mut self.rows, decide)
    }
}
