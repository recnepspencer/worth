//! Recheck the elected row when a sealed edit lands on a different head.
use std::sync::Arc;
use worth_authz::{FieldPolicy, RebacPolicy, RelationKind};
use worth_exec::ExecutionRequestPolicy;
use worth_id::{CommitSeq, HomeId, RecoveryEpoch, SchemaAspectId, ScopeKey, Stamp, TableId};
use worth_relational::{
    admit, apply, ActOp, Admission, AspectDecl, ConflictReason, DbRoot, DerivedDecl, DerivedOutput,
    Error, Fence, Holder, IndexDecl, IndexQuery, LogPosition, Pages, Prepared, RelationDecl, Role,
    Schema, Tx, MAIN,
};
use worth_store::{RamDisk, RamMedia, Store, StoreConfig};
use worth_value::{GraphLaw, Value};

const TEAM: TableId = TableId::new(20);
const MEMBER: TableId = TableId::new(21);
const OWNER: SchemaAspectId = SchemaAspectId::new(21);
const SCORE: SchemaAspectId = SchemaAspectId::new(22);
const WINNER: SchemaAspectId = SchemaAspectId::new(23);
const VIA: u32 = 20;

fn schema(predecessor: bool) -> Schema {
    let elect = DerivedDecl::tracked(WINNER, move |reads, team| {
        let query = IndexQuery::Neighbor {
            key: Value::Int(0).ordered_key().unwrap(),
            end: None,
            inclusive: true,
            predecessor,
        };
        let hit = reads.probe_owned_first(team, SCORE, query)?;
        Ok(DerivedOutput::Inline(vec![Value::UInt(
            hit.map_or(0, |id| id.slot()),
        )]))
    });
    Schema::builder()
        .table(TEAM)
        .table(MEMBER)
        .aspect(AspectDecl::field(OWNER, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(SCORE, MEMBER, FieldPolicy::Open))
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
        .derived(elect.reads_authored_indexes())
        .build()
        .unwrap()
}

fn race(predecessor: bool) {
    let home = HomeId::from_bytes([7; 16]);
    let (store, _) = Store::open(RamMedia::new(&RamDisk::new()), StoreConfig::new(home)).unwrap();
    let pages = Pages::recovering(store.checkpoint_reader().unwrap());
    let schema = schema(predecessor);
    let admission = Arc::new(Admission::default());
    let pins = Arc::default();
    let begin = |root: &Arc<DbRoot>, nonce| {
        let pass = admit::<ActOp>(&admission).unwrap();
        let holder =
            Holder::admit(&admission, Role::Session, Fence::SessionThenPublication).unwrap();
        Tx::new(
            schema.clone(),
            root.clone(),
            MAIN,
            None,
            (&pass, nonce),
            (holder, &pins),
        )
        .unwrap()
    };
    let seal =
        |tx| Prepared::seal_tx(tx, None, ExecutionRequestPolicy::Serial, store.blobs()).unwrap();
    let publish = |root: &DbRoot, tx, lsn| {
        let (delta, snapshot) = seal(tx).admit_on_root(root, None).unwrap().unwrap();
        let stamp = Stamp::new(RecoveryEpoch::new(1), CommitSeq::new(lsn));
        apply(root, &schema, &delta, LogPosition { lsn, stamp }, snapshot).unwrap()
    };
    let genesis = Arc::new(DbRoot::genesis(&schema, home, &pages).unwrap());
    let mut seed = begin(&genesis, 1);
    let team = seed.create_owner(TEAM, ScopeKey::new(1)).unwrap();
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
    let base = Arc::new(publish(&genesis, seed, 1));
    // Removing the opening winner exposes the row at distance five.
    let mut local = begin(&base, 2);
    local.put(members[1], SCORE, score(20)).unwrap();
    let prepared = seal(local);
    let concurrent = |i: usize, distance| {
        let mut tx = begin(&base, 3);
        tx.put(members[i], SCORE, score(distance)).unwrap();
        publish(&base, tx, 2)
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
