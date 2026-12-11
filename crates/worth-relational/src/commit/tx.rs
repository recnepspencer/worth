//! An action's transaction: entity, aspect and relation writes into a
//! copy-on-write candidate of one branch head, read-tracked, off the writer
//! lock. Dropping it is the rollback.

use std::cell::RefCell;
use std::mem;
use std::sync::Arc;

use worth_authz::{Ability, Audience};
use worth_exec::ExecutionBudget;
use worth_id::{BranchId, Derivation, Domain, EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_ptree::Aabb;
use worth_value::Value;

use super::expect::Expectation;
use super::feed::feed_indexes;
use super::governed::Governed;
use super::probes::{spatial_answer, SpatialProbe};
use super::record::Advance;
use super::root::DbRoot;
use super::seal::Advancing;
use crate::constraints::{check_shape, check_stage, reclaim, Facts, Observes};
use crate::effects::EffectIntent;
use crate::git::{BranchRef, CommitKind, CommitMeta, Snapshot, MAX_COMMIT_SUMMARY};
use crate::indexes::IndexSet;
use crate::lifecycle::{CommitOp, GatePass, Holder, Transition};
use crate::naming::PostureCheck;
use crate::rows::{
    aspect_key, cell, directory_key, locate, presence_key, require, Committed, DirectoryRow, Draft,
    RowKey, Scope, RESERVED_CLUSTERS,
};
use crate::schema::Schema;
use crate::Error;

/// One action's pending writes to one branch (and to home rows).
pub struct Tx {
    pub(crate) schema: Schema,
    pub(crate) base: Arc<DbRoot>,
    pub(crate) branch: BranchId,
    pub(crate) reference: BranchRef,
    pub(crate) actor: Option<Audience>,
    /// Whom [`Tx::view`] discloses to without an actor: the principal an
    /// unauthenticated program transition was authorized for.
    pub(crate) observer: Option<Audience>,
    pub(crate) rows: Draft,
    pub(crate) home: Draft,
    pub(crate) indexes: IndexSet,
    pub(crate) effects: Vec<EffectIntent>,
    pub(crate) kind: CommitKind,
    pub(crate) undo_group: u64,
    pub(crate) advancing: Advancing,
    pub(crate) stages: usize,
    /// Preconditions on the head this action read.
    pub(crate) expectations: Vec<Expectation>,
    /// Spatial queries this action ran, re-run at the fence.
    pub(crate) probes: RefCell<Vec<SpatialProbe>>,
    /// What settling this action's derived outputs may spend.
    pub(crate) budget: ExecutionBudget,
    /// Lineage postures its naming operations declared, checked at seal.
    pub(crate) postures: Vec<PostureCheck>,
    /// The session this transaction counts as until its commit is decided.
    pub(crate) held: Option<(Holder, Arc<super::SnapshotPin>)>,
    /// The transition this transaction makes, fixed by the operation that
    /// began it: every spine law it obeys is read from its registry row.
    pub(super) transition: Transition,
    /// Every row rule of the program was checked over the whole branch:
    /// the commit stamps the program's rule set even with no writes.
    pub(super) reconciles: bool,
    /// It records an audit: it commits on its branch even with no row
    /// writes, so the audit is in its history and no rewind passes it.
    pub(crate) audits: bool,
    /// An identified relation's endpoints were written since its half
    /// edges were last settled.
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
    /// A merge preview's reader: only what it observes refuses (S8).
    pub(crate) previewer: Option<Observes>,
    pub(super) blobs: super::blobs::Attachments,
    /// Distinguishes transactions prepared on the same head.
    nonce: u64,
    created: u64,
}

impl Tx {
    /// A transaction on `branch`'s head for the operation `pass` admitted,
    /// which fixes the transition it makes.
    pub(crate) fn new<Op: CommitOp>(
        schema: Schema,
        base: Arc<DbRoot>,
        branch: BranchId,
        actor: Option<Audience>,
        (pass, nonce): (&GatePass<Op>, u64),
    ) -> Result<Self, Error> {
        let reference = *base.reference(branch)?;
        let head = base.graph.get(reference.head)?;
        Ok(Self {
            schema,
            branch,
            reference,
            actor,
            observer: None,
            rows: Draft::new(head.snapshot.rows.clone()),
            home: Draft::new(base.home_rows.clone()),
            indexes: head.snapshot.indexes.clone(),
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
            budget: ExecutionBudget::new(None, None),
            postures: Vec::new(),
            held: None,
            transition: pass.transition(),
            reconciles: false,
            audits: false,
            unfollowed: false,
            edges: std::collections::BTreeMap::new(),
            meta: None,
            governed: Governed::default(),
            delegated: Vec::new(),
            required: Vec::new(),
            previewer: None,
            blobs: Default::default(),
            nonce,
            created: 0,
            base,
        })
    }

    pub fn branch(&self) -> BranchId {
        self.branch
    }

    /// The principal this transaction acts as: the one its session was
    /// begun for, or the definer a schedule firing runs as; `None` when
    /// unauthenticated.
    pub fn actor(&self) -> Option<EntityId> {
        self.actor.map(|audience| audience.principal())
    }

    /// Records `meta` as the account of the commit this transaction makes;
    /// a later note replaces it. Refused when its summary is longer than
    /// [`MAX_COMMIT_SUMMARY`] bytes. A transaction that writes nothing
    /// makes no commit, so its note is dropped with it.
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
    pub(crate) fn audit(&mut self, audit: EffectIntent) {
        self.audits = true;
        self.effects.push(audit);
    }

    /// Bounds what settling this action's derived outputs may spend. A
    /// settlement that passes it refuses the commit with an execution stop
    /// ([`Error::stop`]), never a producer refusal.
    pub fn set_budget(&mut self, budget: ExecutionBudget) {
        self.budget = budget;
    }

    /// Joins this commit to undo group `group` (0 for its own group): an
    /// undo rewinds a whole run of commits that share a non-zero group.
    pub fn set_undo_group(&mut self, group: u64) {
        self.undo_group = group;
    }

    /// Creates an entity of `table` in `cluster`, disclosed under `scope`.
    /// Its slot derives from the branch, its clock, the home's count of
    /// transactions begun and this action's creation count, so the same
    /// sequence of actions mints the same ids.
    /// What distinguishes this transaction from others prepared on the
    /// same head: its branch's head and clock, and its nonce.
    pub(crate) fn distinction(&self) -> Vec<u8> {
        let mut bytes = self.reference.head.to_bytes().to_vec();
        bytes.extend(self.reference.clock.to_le_bytes());
        bytes.extend(self.nonce.to_le_bytes());
        bytes
    }

    pub fn create(
        &mut self,
        table: TableId,
        cluster: u64,
        scope: ScopeKey,
    ) -> Result<EntityId, Error> {
        let entity = self.mint(table);
        self.insert(entity, cluster, scope)?;
        Ok(entity)
    }

    /// The identity of the next entity of `table` this action creates.
    pub(super) fn mint(&mut self, table: TableId) -> EntityId {
        let slot = Derivation::new(Domain::Slot)
            .fixed(&self.branch.get().to_le_bytes())
            .fixed(&self.reference.clock.to_le_bytes())
            .fixed(&self.nonce.to_le_bytes())
            .fixed(&self.created.to_le_bytes())
            .slot();
        self.created += 1;
        EntityId::new(table, slot, 0)
    }

    /// Inserts an entity with a caller-chosen identity.
    pub fn insert(&mut self, entity: EntityId, cluster: u64, scope: ScopeKey) -> Result<(), Error> {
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
        self.rows.put(directory_key(entity), placement.cell())?;
        self.rows
            .put(presence_key(placement, entity), cell(Vec::new()))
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
        check_shape(&self.schema, entity, aspect, &fields)?;
        let placement = require(&mut self.rows, entity)?;
        let key = aspect_key(placement, entity, aspect);
        let before = self.rows.get(&key)?;
        let after = cell(fields);
        reclaim(
            &self.schema,
            &mut self.rows,
            entity,
            placement,
            aspect,
            (before.as_ref(), Some(&after)),
        )?;
        self.note_endpoints(aspect);
        self.rows.put(key, after)
    }

    /// Reads `aspect` of `entity` as this action sees it.
    pub fn get(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
    ) -> Result<Option<Vec<Value>>, Error> {
        let placement = require(&mut self.rows, entity)?;
        Ok(self
            .rows
            .get(&aspect_key(placement, entity, aspect))?
            .map(|fields| fields.to_vec()))
    }

    /// Removes `aspect` from `entity`.
    pub fn remove(&mut self, entity: EntityId, aspect: SchemaAspectId) -> Result<(), Error> {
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
        self.note_endpoints(aspect);
        self.rows.delete(key)
    }

    /// Entities of the spatial `aspect` whose box meets `query`, including
    /// this action's own uncommitted writes. The query is recorded, empty
    /// answer or not, and re-run against the head the commit lands on.
    pub fn spatial(&self, aspect: SchemaAspectId, query: &Aabb) -> Result<Vec<EntityId>, Error> {
        let seen = spatial_answer(&self.schema, &self.indexes, aspect, query)?;
        self.probes.borrow_mut().push(SpatialProbe {
            aspect,
            query: *query,
            seen,
        });
        spatial_answer(
            &self.schema,
            &self.candidate(self.commit_clock()?)?.indexes,
            aspect,
            query,
        )
    }

    /// The head this action would publish at branch clock `clock`: its row
    /// changes applied to the base rows and fed to the base indexes, exactly
    /// as recovery replay rebuilds them.
    pub(crate) fn candidate(&self, clock: u64) -> Result<Snapshot, Error> {
        let changes = self.rows.changes()?;
        let mut rows = self.rows.base().clone();
        rows.apply_phased(&changes, clock)?;
        let indexes = feed_indexes(
            &self.schema,
            self.indexes.clone(),
            (self.rows.base(), &rows),
            &changes,
        )?;
        Ok(Snapshot {
            rows,
            indexes,
            derived: None,
        })
    }

    /// Runs one stage of an ordered batch: `stage` writes, then every law
    /// its writes can affect is checked. A refusal names the stage; the
    /// caller drops the transaction to roll back all stages at once.
    pub fn stage(
        &mut self,
        stage: impl FnOnce(&mut Self) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let index = self.stages;
        self.stages += 1;
        let checked = stage(self).and_then(|()| self.check());
        checked.map_err(|cause| Error::Stage {
            stage: index,
            cause: Box::new(cause),
        })
    }

    /// Runs `decide` over authorization facts as committed when this action
    /// began, never its own writes, so an edge or grant it adds or removes
    /// cannot authorize it. The reads go through its tracked drafts, so the
    /// writer fence re-proves every fact it relied on; refused when a fact
    /// failed to load.
    pub(crate) fn with_facts<R>(
        &mut self,
        decide: impl FnOnce(&Facts<'_, Committed<'_>, Committed<'_>>) -> R,
    ) -> Result<R, Error> {
        let base = self.rows.base().clone();
        let (home, branch) = (
            RefCell::new(mem::replace(&mut self.home, Draft::new(base.clone()))),
            RefCell::new(mem::replace(&mut self.rows, Draft::new(base))),
        );
        let (home_rows, branch_rows) = (Committed(&home), Committed(&branch));
        let facts = Facts::new(&home_rows, &branch_rows);
        let decided = decide(&facts);
        let loaded = facts.settle();
        drop(facts);
        (self.home, self.rows) = (home.into_inner(), branch.into_inner());
        loaded.map(|()| decided)
    }

    /// Checks every law the writes so far can affect.
    pub(crate) fn check(&mut self) -> Result<(), Error> {
        self.follow_written_edges()?;
        let changes = self.rows.changes()?;
        let laws = self.transition.laws();
        check_stage(&self.schema, &mut self.rows, &changes, laws)
    }
}
