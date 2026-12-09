//! An action's transaction: entity, aspect and relation writes into a
//! copy-on-write candidate of one branch head, read-tracked, off the writer
//! lock. Dropping it is the rollback.

use std::cell::RefCell;
use std::mem;
use std::sync::Arc;

use sha2::{Digest, Sha256};
use worth_authz::Audience;
use worth_id::{BranchId, EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_ptree::Aabb;
use worth_value::Value;

use super::expect::Expectation;
use super::feed::feed_indexes;
use super::probes::{spatial_answer, SpatialProbe};
use super::record::Advance;
use super::root::DbRoot;
use super::seal::Advancing;
use crate::constraints::{
    all_edges, aspect_key, check_shape, check_stage, deletion_set, directory_key, locate,
    presence_key, reclaim, require, Edge, Facts, Placement,
};
use crate::effects::EffectIntent;
use crate::git::{BranchRef, CommitKind, Snapshot};
use crate::indexes::IndexSet;
use crate::rows::{cell, Committed, Draft, RowKey, Scope, PRESENCE, RESERVED_CLUSTERS};
use crate::schema::Schema;
use crate::Error;

/// One action's pending writes to one branch (and to home rows).
pub struct Tx {
    pub(crate) schema: Schema,
    pub(crate) base: Arc<DbRoot>,
    pub(crate) branch: BranchId,
    pub(crate) reference: BranchRef,
    pub(crate) actor: Option<Audience>,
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
    /// Distinguishes transactions prepared on the same head.
    nonce: u64,
    created: u64,
}

impl Tx {
    pub(crate) fn new(
        schema: Schema,
        base: Arc<DbRoot>,
        branch: BranchId,
        actor: Option<Audience>,
        nonce: u64,
    ) -> Result<Self, Error> {
        let reference = *base.reference(branch)?;
        let head = base.graph.get(reference.head)?;
        let (rows, indexes) = (
            Draft::new(head.snapshot.rows.clone()),
            head.snapshot.indexes.clone(),
        );
        let home = Draft::new(base.home_rows.clone());
        Ok(Self {
            schema,
            branch,
            reference,
            actor,
            rows,
            home,
            indexes,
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
            nonce,
            created: 0,
            base,
        })
    }

    pub fn branch(&self) -> BranchId {
        self.branch
    }

    /// Enqueues an outbound effect; it becomes `Pending` in the same commit
    /// and is dispatched only after that commit is durable.
    pub fn enqueue_effect(&mut self, intent: EffectIntent) {
        self.effects.push(intent);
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
    pub fn create(
        &mut self,
        table: TableId,
        cluster: u64,
        scope: ScopeKey,
    ) -> Result<EntityId, Error> {
        let mut hash = Sha256::new();
        hash.update(b"worth.relational.slot\0");
        hash.update(self.branch.get().to_le_bytes());
        hash.update(self.reference.clock.to_le_bytes());
        hash.update(self.nonce.to_le_bytes());
        hash.update(self.created.to_le_bytes());
        let digest: [u8; 32] = hash.finalize().into();
        self.created += 1;
        let slot = u64::from_le_bytes(digest[..8].try_into().expect("eight bytes")) >> 1;
        let entity = EntityId::new(table, slot, 0);
        self.insert(entity, cluster, scope)?;
        Ok(entity)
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
        let placement = Placement { cluster, scope };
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
    pub fn put(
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
        self.rows.delete(key)
    }

    /// Adds the edge `from -[relation]-> to` (and its reverse, for a
    /// symmetric relation).
    pub fn relate(&mut self, relation: u32, from: EntityId, to: EntityId) -> Result<(), Error> {
        let decl = self.schema.relation(relation)?;
        let symmetric = decl.symmetric;
        Edge {
            kind: relation,
            from,
            to,
        }
        .put(&mut self.rows)?;
        if symmetric {
            Edge {
                kind: relation,
                from: to,
                to: from,
            }
            .put(&mut self.rows)?;
        }
        Ok(())
    }

    pub fn unrelate(&mut self, relation: u32, from: EntityId, to: EntityId) -> Result<(), Error> {
        let symmetric = self.schema.relation(relation)?.symmetric;
        Edge {
            kind: relation,
            from,
            to,
        }
        .delete(&mut self.rows)?;
        if symmetric {
            Edge {
                kind: relation,
                from: to,
                to: from,
            }
            .delete(&mut self.rows)?;
        }
        Ok(())
    }

    /// The targets of `from`'s `relation` edges.
    pub fn targets(&mut self, relation: u32, from: EntityId) -> Result<Vec<EntityId>, Error> {
        crate::constraints::targets(&mut self.rows, from, relation)
    }

    /// Deletes `entity` with everything its delete rules take along; returns
    /// the deleted entities, `entity` first.
    pub fn delete(&mut self, entity: EntityId) -> Result<Vec<EntityId>, Error> {
        let doomed = deletion_set(&self.schema, &mut self.rows, entity)?;
        for member in &doomed {
            self.erase(*member)?;
        }
        Ok(doomed)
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
            &self.candidate(self.reference.clock + 1)?.indexes,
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
        let changes = self.rows.changes()?;
        check_stage(&self.schema, &mut self.rows, &changes)
    }

    fn erase(&mut self, entity: EntityId) -> Result<(), Error> {
        let Some(placement) = locate(&mut self.rows, entity)? else {
            return Ok(());
        };
        let mut aspects = Vec::new();
        self.rows.scan(
            &RowKey::entity_range(Scope::Branch, placement.cluster, entity),
            |key, fields| {
                aspects.push((*key, fields.clone()));
            },
        )?;
        for (key, before) in aspects {
            if key.aspect() != PRESENCE {
                reclaim(
                    &self.schema,
                    &mut self.rows,
                    entity,
                    placement,
                    key.aspect(),
                    (Some(&before), None),
                )?;
            }
            self.rows.delete(key)?;
        }
        let mut edges = Vec::new();
        for range in all_edges(entity) {
            self.rows.scan(&range, |key, _| {
                edges.extend(Edge::from_out_row(key).or_else(|| Edge::from_in_row(key)))
            })?;
        }
        for edge in edges {
            edge.delete(&mut self.rows)?;
        }
        self.rows.delete(directory_key(entity))
    }
}
