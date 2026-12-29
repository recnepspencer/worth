//! Recheck producer reads when a sealed edit lands on a different head.
mod carried_drafts;
mod causal_history;
mod combined_fence;
mod field_work;
mod keyed_children;
mod lane_stages;
mod linked_replay;
mod mixed_grids;
mod moved_ranks;
mod paged_ranges;
mod ranked_probes;
mod ranked_scaling;
mod ranked_waves;
mod region_covers;
mod replayed_provenance;
mod reused_answers;
mod reused_probes;
mod reused_scaling;
mod seal_work;
mod settled_names;
mod settled_stages;
mod spill_residency;
mod unseen_rows;

use std::sync::Arc;
use worth_authz::{
    Ability, Audience, FieldPolicy, Grant, GrantTarget, RebacPolicy, RelationKind, Rights,
};
use worth_exec::{
    issue_root_work, unbounded_budget, uncancellable_token, ExecutionRequestPolicy, Work,
};
use worth_id::{
    CommitSeq, EntityId, HomeId, RecoveryEpoch, SchemaAspectId, ScopeKey, Stamp, TableId,
};
use worth_relational::{
    admit, apply, ActOp, Admission, AspectDecl, CommitOp, ConflictReason, DbRoot, DerivedDecl,
    DerivedOutput, Error, Fence, Holder, IndexDecl, IndexQuery, LogPosition, Pages, Prepared,
    RelationDecl, Role, Schema, SchemaBuilder, SnapshotPins, Tx, MAIN,
};
use worth_store::{RamDisk, RamMedia, Store, StoreConfig};
use worth_value::{GraphLaw, Value};

const TEAM: TableId = TableId::new(20);
const MEMBER: TableId = TableId::new(21);
const OWNER: SchemaAspectId = SchemaAspectId::new(21);
const SCORE: SchemaAspectId = SchemaAspectId::new(22);
const WINNER: SchemaAspectId = SchemaAspectId::new(23);
const RANK: SchemaAspectId = SchemaAspectId::new(24);
const TAG: SchemaAspectId = SchemaAspectId::new(25);
const VIA: u32 = 20;
const ACTOR: EntityId = EntityId::new(TableId::new(33), 1, 0);

/// The work of a caller that neither bounds nor cancels its request.
fn unbounded(policy: ExecutionRequestPolicy) -> Work {
    issue_root_work(policy, unbounded_budget(), uncancellable_token())
}

fn actor() -> Option<Audience> {
    Some(Audience::new(
        ACTOR,
        MAIN,
        worth_value::Timestamp::UNIX_EPOCH,
    ))
}

fn neighbor(predecessor: bool) -> IndexQuery {
    IndexQuery::Neighbor {
        key: Value::Int(0).ordered_key().unwrap(),
        end: None,
        inclusive: true,
        predecessor,
    }
}

fn members() -> SchemaBuilder {
    Schema::builder()
        .table(TEAM)
        .table(MEMBER)
        .aspect(AspectDecl::field(OWNER, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(SCORE, MEMBER, FieldPolicy::Open))
        .relation(RelationDecl::new(VIA, MEMBER, TEAM).laws(&[
            GraphLaw::Cardinality {
                max_out: Some(1),
                max_in: None,
            },
            GraphLaw::SamePartition,
        ]))
        .policy(RebacPolicy::new().inherit_through(RelationKind::new(VIA)))
        .disclosed_with(MEMBER, TEAM, VIA)
        .index(IndexDecl::Ordered {
            aspect: SCORE,
            field: 0,
        })
        .partition_index(SCORE, OWNER)
}

fn schema(predecessor: bool) -> Schema {
    let elect = DerivedDecl::tracked(WINNER, move |reads, team| {
        let hit = reads.probe_owned_first(team, SCORE, neighbor(predecessor))?;
        Ok(DerivedOutput::Inline(vec![Value::UInt(
            hit.map_or(0, |id| id.slot()),
        )]))
    });
    members()
        .aspect(AspectDecl::field(WINNER, TEAM, FieldPolicy::Open))
        .derived(elect.reads_authored_indexes())
        .build()
        .unwrap()
}

struct Race {
    schema: Schema,
    store: Store,
    admission: Arc<Admission>,
    pins: Arc<SnapshotPins>,
    genesis: Arc<DbRoot>,
}

impl Race {
    fn new(schema: Schema) -> Self {
        let home = HomeId::from_bytes([7; 16]);
        let (store, _) =
            Store::open(RamMedia::new(&RamDisk::new()), StoreConfig::new(home)).unwrap();
        let pages = Pages::recovering(store.checkpoint_reader().unwrap());
        let genesis = Arc::new(DbRoot::genesis(&schema, home, &pages).unwrap());
        Self {
            schema,
            store,
            admission: Arc::default(),
            pins: Arc::default(),
            genesis,
        }
    }

    fn begin(&self, root: &Arc<DbRoot>, nonce: u64) -> Tx {
        self.begin_as(None, root, nonce)
    }

    /// Commits the actor, who may read `scope`, and what `seed` writes.
    fn seeded(&self, scope: ScopeKey, seed: impl FnOnce(&mut Tx)) -> Arc<DbRoot> {
        let mut tx = self.begin(&self.genesis, 1);
        tx.set_principal(ACTOR, true).unwrap();
        for (slot, target, rights) in [
            (1, GrantTarget::Scope(scope), Rights::of(&[Ability::Read])),
            (2, GrantTarget::Branch(MAIN), Rights::BRANCH_LIFECYCLE),
        ] {
            let grant = EntityId::new(TableId::new(34), slot, 0);
            tx.grant(&Grant::allow(grant, ACTOR, rights, target))
                .unwrap();
        }
        seed(&mut tx);
        self.publish(&self.genesis, &self.seal(tx), 1)
    }

    fn begin_as(&self, actor: Option<Audience>, root: &Arc<DbRoot>, nonce: u64) -> Tx {
        self.begin_for::<ActOp>(actor, root, nonce)
    }

    fn begin_for<Op: CommitOp>(
        &self,
        actor: Option<Audience>,
        root: &Arc<DbRoot>,
        nonce: u64,
    ) -> Tx {
        let pass = admit::<Op>(&self.admission).unwrap();
        let holder = Holder::admit(
            &self.admission,
            Role::Session,
            Fence::SessionThenPublication,
        )
        .unwrap();
        Tx::new(
            self.schema.clone(),
            root.clone(),
            MAIN,
            actor,
            (&pass, nonce),
            (holder, &self.pins),
        )
        .unwrap()
    }

    fn seal(&self, tx: Tx) -> Prepared {
        Prepared::seal_tx(
            tx,
            None,
            None,
            ExecutionRequestPolicy::Serial,
            self.store.blobs(),
            &|| Ok(worth_value::Timestamp::UNIX_EPOCH),
        )
        .unwrap()
    }

    fn publish(&self, root: &DbRoot, prepared: &Prepared, lsn: u64) -> Arc<DbRoot> {
        let (delta, snapshot) = prepared.admit_on_root(root, None).unwrap().unwrap();
        let stamp = Stamp::new(RecoveryEpoch::new(1), CommitSeq::new(lsn));
        Arc::new(
            apply(
                root,
                &self.schema,
                &delta,
                LogPosition { lsn, stamp },
                snapshot,
            )
            .unwrap(),
        )
    }
}

fn race(predecessor: bool) {
    let db = Race::new(schema(predecessor));
    let mut seed = db.begin(&db.genesis, 1);
    let team = seed
        .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
        .unwrap();
    let mut members = Vec::new();
    for _ in 0..4 {
        let id = seed.create_child(MEMBER, team).unwrap();
        seed.put(id, OWNER, vec![Value::Entity(team)]).unwrap();
        members.push(id);
    }
    members.sort_unstable();
    let score = |distance: i64| vec![Value::Int(if predecessor { -distance } else { distance })];
    for (&id, distance) in members.iter().zip([10, 0, 5, 10]) {
        seed.put(id, SCORE, score(distance)).unwrap();
    }
    let base = db.publish(&db.genesis, &db.seal(seed), 1);
    // Removing the opening winner exposes the row at distance five.
    let mut local = db.begin(&base, 2);
    local.put(members[1], SCORE, score(20)).unwrap();
    let prepared = db.seal(local);
    let concurrent = |i: usize, distance| {
        let mut tx = db.begin(&base, 3);
        tx.put(members[i], SCORE, score(distance)).unwrap();
        db.publish(&base, &db.seal(tx), 2)
    };
    // The opening winner masks every one of these edits before our move.
    assert!(prepared.admit_on_root(&concurrent(3, 5), None).is_ok());
    for head in [concurrent(0, 5), concurrent(3, 2), concurrent(2, 9)] {
        assert!(matches!(
            prepared.admit_on_root(&head, None),
            Err(Error::Conflict(ConflictReason::ReadSetChanged))
        ));
    }
}

#[test]
fn moving_the_opening_winner_cannot_mask_a_concurrent_change_to_its_replacement() {
    race(false);
    race(true);
}

fn ranked_schema() -> Schema {
    let (projection, index) = DerivedDecl::rank_index(MEMBER, RANK, FieldPolicy::Open);
    let elect = DerivedDecl::tracked(WINNER, |reads, subject| {
        if reads.get(subject, TAG)?.is_none() {
            return Ok(DerivedOutput::Absent);
        }
        let team = reads.follow(subject, OWNER, 0)?.unwrap();
        let hit = reads.probe_owned_first(team, SCORE, neighbor(false))?;
        Ok(DerivedOutput::Inline(vec![Value::UInt(
            hit.map_or(0, |id| id.slot()),
        )]))
    });
    members()
        .aspect(AspectDecl::field(RANK, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(TAG, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(WINNER, MEMBER, FieldPolicy::Open))
        .aspect(projection)
        .derived(index)
        .derived(elect.ranked(RANK, OWNER, 1).reads_authored_indexes())
        .build()
        .unwrap()
}

fn rank_race(score: i64, moved: i64, retag: bool) {
    let db = Race::new(ranked_schema());
    let mut seed = db.begin(&db.genesis, 1);
    let team = seed
        .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
        .unwrap();
    let mut member = |rank| {
        let id = seed.create_child(MEMBER, team).unwrap();
        seed.put(id, OWNER, vec![Value::Entity(team)]).unwrap();
        seed.put(id, RANK, vec![Value::UInt(rank)]).unwrap();
        id
    };
    let a = member(20);
    let b = member(6);
    let reader = member(10);
    seed.put(a, SCORE, vec![Value::Int(score)]).unwrap();
    seed.put(b, SCORE, vec![Value::Int(50)]).unwrap();
    let tag = if retag {
        Value::UInt(1)
    } else {
        Value::Bool(true)
    };
    seed.put(reader, TAG, vec![tag]).unwrap();
    let base = db.publish(&db.genesis, &db.seal(seed), 1);
    let winner = |root: &Arc<DbRoot>| db.begin(root, 4).get(reader, WINNER).unwrap().unwrap();
    assert_eq!(winner(&base), [Value::UInt(b.slot())]);

    let mut local = db.begin(&base, 2);
    local.put(a, RANK, vec![Value::UInt(5)]).unwrap();
    if retag {
        // Force the reader to settle even though B still wins locally.
        local.put(reader, TAG, vec![Value::UInt(2)]).unwrap();
    }
    let prepared = db.seal(local);
    let elected = if score < 50 { a } else { b };
    assert_eq!(
        winner(&db.publish(&base, &prepared, 2)),
        [Value::UInt(elected.slot())]
    );

    // A is above the reader's rank on both unedited heads.
    let mut concurrent = db.begin(&base, 3);
    concurrent.put(a, SCORE, vec![Value::Int(moved)]).unwrap();
    let head = db.publish(&base, &db.seal(concurrent), 2);
    assert_eq!(winner(&head), [Value::UInt(b.slot())]);
    let refusal = prepared
        .admit_on_root(&head, None)
        .err()
        .expect("admitted a stale winner");
    assert!(matches!(
        refusal,
        Error::Conflict(ConflictReason::ReadSetChanged)
    ));
}

#[test]
fn lowering_rank_cannot_elect_a_row_that_concurrently_left_the_empty_opening_gap() {
    rank_race(10, 100, false);
}

#[test]
fn lowering_rank_cannot_preserve_the_opening_winner_when_a_closer_row_moves_in() {
    rank_race(100, 10, true);
}

/// A probe of the closed unit cube at `x`, and the grid cells posting it.
fn unit_cube(x: i64) -> (IndexQuery, Vec<Value>) {
    let low = f64::from(i32::try_from(x).unwrap());
    let corners = ([low; 3], [low + 1.0; 3]);
    let cover = worth_ptree::Aabb::quantize(corners.0, corners.1).unwrap();
    let cells = cover.min().into_iter().chain(cover.max());
    let cells = cells.map(Value::Int).collect();
    (IndexQuery::Overlap(cover, corners, Vec::new()), cells)
}
