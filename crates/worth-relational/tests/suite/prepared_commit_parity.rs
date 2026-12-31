//! Single-pass `CommitRecord` encoding across preview and land
//! produces bit-identical WAL bytes and `CommitId` digests as standard staging, and preserving
//! `stages.indexes` across settlement matches full replay across both probeable and non-probeable
//! indexes.

use std::sync::Arc;
use worth_authz::{Audience, FieldPolicy, RebacPolicy, RelationKind};
use worth_exec::ExecutionRequestPolicy;
use worth_id::{
    CommitSeq, EntityId, HomeId, RecoveryEpoch, SchemaAspectId, ScopeKey, Stamp, TableId,
};
use worth_relational::{
    admit, apply, stage, ActOp, Admission, AspectDecl, DbRoot, DerivedDecl, DerivedOutput, Fence,
    Holder, IndexDecl, IndexQuery, LogPosition, LoggedDelta, Pages, Prepared, ReadView,
    RelationDecl, Role, Schema, SnapshotPins, Tx, MAIN,
};
use worth_store::{RamDisk, RamMedia, Store, StoreConfig};
use worth_value::{decode_admitted, DecodeBudget, GraphLaw, Timestamp, Value};

const TEAM: TableId = TableId::new(40);
const MEMBER: TableId = TableId::new(41);
const OWNER: SchemaAspectId = SchemaAspectId::new(41);
const SCORE: SchemaAspectId = SchemaAspectId::new(42);
const LABEL: SchemaAspectId = SchemaAspectId::new(43);
const WINNER: SchemaAspectId = SchemaAspectId::new(44);
const VIA: u32 = 40;

fn schema() -> Schema {
    let elect = DerivedDecl::tracked(WINNER, |reads, team| {
        let hit = reads.probe_owned_first(
            team,
            SCORE,
            IndexQuery::Neighbor {
                key: Value::Int(0).ordered_key().unwrap(),
                end: None,
                inclusive: true,
                predecessor: false,
            },
        )?;
        Ok(DerivedOutput::Inline(vec![Value::UInt(
            hit.map_or(0, EntityId::slot),
        )]))
    });
    Schema::builder()
        .table(TEAM)
        .table(MEMBER)
        .aspect(AspectDecl::field(OWNER, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(SCORE, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(LABEL, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(WINNER, TEAM, FieldPolicy::Open))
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
        .index(IndexDecl::Text {
            aspect: LABEL,
            field: 0,
        })
        .derived(elect.reads_authored_indexes())
        .build()
        .unwrap()
}

struct World {
    schema: Schema,
    store: Store,
    admission: Arc<Admission>,
    pins: Arc<SnapshotPins>,
    genesis: Arc<DbRoot>,
}

impl World {
    fn new() -> Self {
        let schema = schema();
        let home = HomeId::from_bytes([19; 16]);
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

    fn begin(&self, root: &Arc<DbRoot>, nonce: worth_relational::TxNonce) -> Tx {
        let pass = admit::<ActOp>(&self.admission).unwrap();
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
            None,
            (&pass, nonce),
            (holder, &self.pins),
        )
        .unwrap()
    }

    fn seal_members(
        &self,
        root: &Arc<DbRoot>,
        nonce: worth_relational::TxNonce,
        scores: &[(i64, &str)],
    ) -> Prepared {
        use worth_authz::{Ability, Grant, GrantTarget, Rights};
        let mut tx = self.begin(root, nonce);
        let reader = EntityId::new(TableId::new(1), 1, 0);
        let scope = ScopeKey::__from_raw_storage(1);
        tx.set_principal(reader, true).unwrap();
        tx.grant(&Grant::allow(
            EntityId::new(TableId::new(91), 1, 0),
            reader,
            Rights::of(&[Ability::Read]),
            GrantTarget::Scope(scope),
        ))
        .unwrap();
        tx.grant(&Grant::allow(
            EntityId::new(TableId::new(91), 2, 0),
            reader,
            Rights::of(&[Ability::Read]),
            GrantTarget::Branch(MAIN),
        ))
        .unwrap();
        let team = tx.create_owner(TEAM, scope).unwrap();
        for &(score, label) in scores {
            let member = tx.create_child(MEMBER, team).unwrap();
            tx.put(member, OWNER, vec![Value::Entity(team)]).unwrap();
            tx.put(member, SCORE, vec![Value::Int(score)]).unwrap();
            tx.put(member, LABEL, vec![Value::text(label)]).unwrap();
        }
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
}

#[test]
fn prepared_commit_bytes_match_standard_logged_delta_and_digest() {
    let world = World::new();
    let samples = &[(15, "alpha"), (5, "beta"), (42, "gamma")];
    let operation =
        worth_relational::TxNonce::new(1, [0; 32], worth_store::BirthKey::new([19; 32]));
    let p_a = world.seal_members(&world.genesis, operation.clone(), samples);
    let p_b = world.seal_members(&world.genesis, operation, samples);

    let (delta_a, snap_a) = p_a.admit_on_root(&world.genesis, None).unwrap().unwrap();
    let (delta_b, snap_b) = p_b.admit_on_root(&world.genesis, None).unwrap().unwrap();

    let staged_a = stage(&world.genesis, &world.schema, &delta_a, snap_a).unwrap();
    let staged_b = stage(&world.genesis, &world.schema, &delta_b, snap_b).unwrap();
    assert_eq!(staged_a.commit, staged_b.commit);
    let (again, snap) = p_b.admit_on_root(&world.genesis, None).unwrap().unwrap();
    let landed = stage(&world.genesis, &world.schema, &again, snap).unwrap();
    assert_eq!(landed.commit, staged_b.commit);
    let [worth_relational::RefOp::PublishCommit(a)] = delta_b.ops() else {
        panic!()
    };
    let [worth_relational::RefOp::PublishCommit(b)] = again.ops() else {
        panic!()
    };
    assert!(std::ptr::eq(a.column().unwrap(), b.column().unwrap()));
    let fresh = worth_value::encode_column(delta_a.commit().unwrap()).unwrap();
    assert_eq!(b.column().unwrap().as_bytes(), fresh.as_bytes());
    let mut changed = again.clone();
    let worth_relational::RootDelta::Transaction { ops, .. } = &mut changed else {
        panic!()
    };
    let [worth_relational::RefOp::PublishCommit(mutated)] = ops.as_mut_slice() else {
        panic!()
    };
    mutated.writes.clear();
    assert_ne!(mutated.column().unwrap().as_bytes(), fresh.as_bytes());
    assert_eq!(b.column().unwrap().as_bytes(), fresh.as_bytes());
    let log_a = LoggedDelta::prepare(delta_a.clone()).unwrap();
    let log_b = LoggedDelta::prepare(again).unwrap();
    let bytes_a = log_a.finish(12345).unwrap();
    let bytes_b = log_b.finish(12345).unwrap();
    assert_eq!(
        bytes_a, bytes_b,
        "spliced CommitRecord must be bit-identical"
    );

    let decoded: LoggedDelta = decode_admitted(&bytes_b, DecodeBudget::STORED).unwrap();
    assert_eq!(decoded.clock, 12345);
    assert_eq!(decoded.delta, delta_a);
}

#[test]
fn preserved_settlement_indexes_match_replayed_indexes_across_all_index_kinds() {
    let world = World::new();
    let prepared = world.seal_members(
        &world.genesis,
        worth_relational::TxNonce::new(1, [0; 32], worth_store::BirthKey::new([19; 32])),
        &[(20, "needle"), (7, "other"), (35, "needle")],
    );
    let (delta, sealed_snap) = prepared
        .admit_on_root(&world.genesis, None)
        .unwrap()
        .unwrap();
    assert!(sealed_snap.is_some());

    let pos = LogPosition {
        lsn: 1,
        stamp: Stamp::new(RecoveryEpoch::new(1), CommitSeq::new(1)),
    };
    let live_root =
        Arc::new(apply(&world.genesis, &world.schema, &delta, pos, sealed_snap).unwrap());
    let replayed_root = Arc::new(apply(&world.genesis, &world.schema, &delta, pos, None).unwrap());

    let audience = Audience::new(
        EntityId::new(TableId::new(1), 1, 0),
        MAIN,
        Timestamp::from_unix_micros(0),
    );
    let live_view = ReadView::at(world.schema.clone(), live_root.clone(), audience, None).unwrap();
    let replay_view =
        ReadView::at(world.schema.clone(), replayed_root.clone(), audience, None).unwrap();

    let live_ordered = live_view
        .ordered(SCORE, 0, Value::Int(0)..=Value::Int(100))
        .unwrap();
    let replay_ordered = replay_view
        .ordered(SCORE, 0, Value::Int(0)..=Value::Int(100))
        .unwrap();
    assert_eq!(live_ordered, replay_ordered);
    assert_eq!(live_ordered.len(), 3);

    // Non-probeable Text index must also match full replay verbatim.
    let live_text = live_view.rank(LABEL, &["needle"], 10).unwrap();
    let replay_text = replay_view.rank(LABEL, &["needle"], 10).unwrap();
    assert_eq!(live_text, replay_text);
    assert_eq!(live_text.len(), 2);
}

#[test]
fn packed_wal_blocks_restore_the_exact_column_and_late_clock_or_refuse_the_record() {
    use worth_relational::{directory_key, LoggedWrite, RootDelta};

    let writes = (0..50_000)
        .map(|slot| LoggedWrite::authored(directory_key(EntityId::new(MEMBER, slot, 0)), None))
        .collect();
    let delta = RootDelta::transaction(Vec::new(), writes);
    let log = LoggedDelta::prepare(delta.clone()).unwrap();
    let raw = log.bytes().to_vec();
    assert!(raw.len() > 2 << 20);
    let packed = log.pack().unwrap().finish(-37).unwrap();
    assert!(packed.len() < raw.len() / 2);
    let recovered = LoggedDelta::from_record(&packed).unwrap();
    assert_eq!(recovered.clock, -37);
    assert_eq!(recovered.delta, delta);
    let canonical = LoggedDelta::prepare(delta).unwrap().finish(-37).unwrap();
    assert_eq!(
        worth_value::encode_column(&recovered).unwrap().as_bytes(),
        canonical
    );
    assert_eq!(
        LoggedDelta::from_record(&canonical).unwrap().delta,
        recovered.delta
    );

    // The logical length and both lengths of a block are untrusted.
    for offset in [17, 21, 25] {
        for bad in [0u32, u32::MAX] {
            let mut forged = packed.clone();
            forged[offset..offset + 4].copy_from_slice(&bad.to_le_bytes());
            assert!(LoggedDelta::from_record(&forged).is_err());
        }
    }
    for end in [16, 17, 20, 24, 28, packed.len() - 1] {
        assert!(LoggedDelta::from_record(&packed[..end]).is_err());
    }
    let mut trailing = packed;
    trailing.push(0);
    assert!(LoggedDelta::from_record(&trailing).is_err());
}
