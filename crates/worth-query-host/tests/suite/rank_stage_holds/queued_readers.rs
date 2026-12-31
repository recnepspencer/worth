//! Plane subscribes to the index of Measure, so the change to width queues
//! only Measure and the reader. A direct output read would mark Plane up
//! front, hiding the change of hold during dispatch.
use std::sync::Arc;
use worth_authz::{FieldPolicy, RebacPolicy, RelationKind};
use worth_exec::ExecutionRequestPolicy;
use worth_id::{
    CommitSeq, EntityId, HomeId, RecoveryEpoch, SchemaAspectId, ScopeKey, Stamp, TableId,
};
use worth_relational::{
    admit, apply, ActOp, Admission, AspectDecl, DbRoot, DerivedDecl, DerivedOutput, DerivedReads,
    EmittedEndpoint, Fence, Holder, IndexDecl, IndexQuery, LogPosition, NamingScheme, Pages,
    Prepared, RelationDecl, Role, Schema, SnapshotPins, Tx, Unproduced, MAIN,
};
use worth_store::{RamDisk, RamMedia, Store, StoreConfig};
use worth_value::{Footprint, GraphLaw, InlineBytes, Value};

const BENCH: TableId = TableId::new(20);
const PLANK: TableId = TableId::new(21);
const SHAVING: TableId = TableId::new(22);
const OWNER: SchemaAspectId = SchemaAspectId::new(21);
const WIDTH: SchemaAspectId = SchemaAspectId::new(22);
const RANK: SchemaAspectId = SchemaAspectId::new(23);
const PARENT: SchemaAspectId = SchemaAspectId::new(24);
const GUIDE: SchemaAspectId = SchemaAspectId::new(25);
const CHECK: SchemaAspectId = SchemaAspectId::new(26);
const MEASURE: SchemaAspectId = SchemaAspectId::new(27);
const PLANE: SchemaAspectId = SchemaAspectId::new(28);
const INSPECT: SchemaAspectId = SchemaAspectId::new(29);
const CURL: u32 = 30;

fn finished(
    reads: &mut DerivedReads<'_, '_>,
    id: EntityId,
    field: SchemaAspectId,
) -> Result<bool, Unproduced> {
    let Some(curl) = reads.follow(id, field, 0)? else {
        return Ok(false);
    };
    // A second wake could repair a stale value. Reject it on first use.
    assert_eq!(reads.name_of(curl)?, None, "cut still named");
    Ok(true)
}

fn plane(names: &NamingScheme) -> DerivedDecl {
    let scheme = names.id();
    DerivedDecl::tracked(PLANE, move |r, id| {
        if r.get(id, RANK)?.unwrap()[0] != Value::UInt(0) {
            return Ok(DerivedOutput::Absent);
        }
        let bench = r.follow(id, OWNER, 0)?.unwrap();
        let positive = IndexQuery::Neighbor {
            key: Value::UInt(1).ordered_key().unwrap(),
            end: None,
            inclusive: true,
            predecessor: false,
        };
        let cut = r.probe_owned_first(bench, MEASURE, positive)?.is_some();
        let slot = || InlineBytes::try_new([1]).unwrap();
        r.emit(SHAVING, slot(), vec![(PARENT, vec![Value::Entity(bench)])])?;
        r.emit_link(
            CURL,
            EmittedEndpoint::Live(id),
            EmittedEndpoint::Local(slot()),
        )?;
        if cut {
            r.emit_birth(SHAVING, slot(), scheme, slot())?;
        } else {
            r.emit_retirement(SHAVING, slot())?;
        }
        Ok(DerivedOutput::Inline(vec![Value::Bool(cut)]))
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Schedule {
    Authored,
    Refined,
}

fn schema(schedule: Schedule) -> Schema {
    let names = NamingScheme::entity("planing", "shavings", 1, "cuts", SHAVING, vec![]);
    let plane = plane(&names);
    let measure = DerivedDecl::tracked(MEASURE, |r, id| {
        let width = r.get(id, WIDTH)?.unwrap();
        let [Value::UInt(width)] = *width else {
            panic!()
        };
        let guided = finished(r, id, GUIDE)?;
        Ok(DerivedOutput::Inline(vec![Value::UInt(
            width + u64::from(guided),
        )]))
    });
    let inspect = DerivedDecl::tracked(INSPECT, |r, id| {
        Ok(DerivedOutput::Inline(vec![Value::Bool(finished(
            r, id, CHECK,
        )?)]))
    });
    let (field, posting) = DerivedDecl::rank_index(PLANK, RANK, FieldPolicy::Open);
    // v2-guard: global-footprint hold the entire partition while testing queued readers
    let posting = posting.footprint(RANK, |_| Ok(Footprint::All.into()));
    let plane = if schedule == Schedule::Refined {
        // v2-guard: global-footprint hold every reader behind the pending Measure projection
        plane.footprint(MEASURE, |_| Ok(Footprint::All.into()))
    } else {
        plane
    };
    let mut builder = Schema::builder().table(BENCH).table(PLANK).table(SHAVING);
    for aspect in [OWNER, WIDTH, RANK, GUIDE, CHECK, MEASURE, PLANE, INSPECT] {
        builder = builder.aspect(AspectDecl::field(aspect, PLANK, FieldPolicy::Open));
    }
    let mut policy = RebacPolicy::new();
    for (via, table) in [(20, PLANK), (21, SHAVING)] {
        policy = policy.inherit_through(RelationKind::new(via));
        builder = builder
            .relation(RelationDecl::new(via, table, BENCH).laws(&[
                GraphLaw::Cardinality {
                    max_out: Some(1),
                    max_in: None,
                },
                GraphLaw::SamePartition,
            ]))
            .disclosed_with(table, BENCH, via);
    }
    builder
        .policy(policy)
        .naming(names)
        .aspect(field)
        .derived(posting)
        .aspect(AspectDecl::field(PARENT, SHAVING, FieldPolicy::Open))
        .relation(RelationDecl::new(CURL, PLANK, SHAVING))
        .index(IndexDecl::Ordered {
            aspect: MEASURE,
            field: 0,
        })
        .partition_index(MEASURE, OWNER)
        .derived(measure.ranked(RANK, OWNER).observes(
            worth_relational::Observed::Names(SHAVING),
            worth_relational::Reach::EarlierRanks,
        ))
        .derived(
            plane
                .emits(SHAVING)
                .disclosed_emission(SHAVING, PARENT)
                .emits_link(CURL)
                .ranked(RANK, OWNER)
                .observes(
                    worth_relational::Observed::Index(MEASURE),
                    worth_relational::Reach::Settled,
                )
                .reads_indexes(),
        )
        .derived(inspect.ranked(RANK, OWNER).observes(
            worth_relational::Observed::Names(SHAVING),
            worth_relational::Reach::Settled,
        ))
        .build()
        .unwrap()
}

fn finish_cut(policy: ExecutionRequestPolicy, schedule: Schedule, same_plank: bool) {
    let schema = schema(schedule);
    let home = HomeId::from_bytes([7; 16]);
    let (store, _) = Store::open(RamMedia::new(&RamDisk::new()), StoreConfig::new(home)).unwrap();
    let pages = Pages::recovering(store.checkpoint_reader().unwrap());
    let root = Arc::new(DbRoot::genesis(&schema, home, &pages).unwrap());
    let admission = Arc::<Admission>::default();
    let pins = Arc::<SnapshotPins>::default();
    let begin = |root, nonce| {
        let pass = admit::<ActOp>(&admission).unwrap();
        let holder =
            Holder::admit(&admission, Role::Session, Fence::SessionThenPublication).unwrap();
        Tx::new(
            schema.clone(),
            root,
            MAIN,
            None,
            (
                &pass,
                worth_relational::TxNonce::new(
                    nonce,
                    [0; 32],
                    worth_store::BirthKey::new([19; 32]),
                ),
            ),
            (holder, &pins),
        )
        .unwrap()
    };
    let publish = |root: &DbRoot, tx, lsn| {
        let mut prepared = Prepared::seal_tx(tx, None, None, policy, store.blobs(), &|| {
            Ok(worth_value::Timestamp::UNIX_EPOCH)
        })
        .unwrap();
        let (delta, snapshot) = prepared.admit_on_root(root, None).unwrap().unwrap();
        let stamp = Stamp::new(RecoveryEpoch::new(1), CommitSeq::new(lsn));
        let next = apply(root, &schema, &delta, LogPosition { lsn, stamp }, snapshot).unwrap();
        let report = prepared.take_details().0;
        assert!(report.dag_waves > 0);
        if schedule == Schedule::Authored && lsn == 2 {
            // Measure publishes its index, Plane retires the name, and only
            // then can the queued reader consume the retirement.
            assert_eq!((report.dag_waves, report.dag_nodes_executed), (3, 3));
        }
        Arc::new(next)
    };
    let mut seed = begin(root.clone(), 1);
    let bench = seed
        .create_owner(BENCH, ScopeKey::__from_raw_storage(1))
        .unwrap();
    let [first, next] = [0, 1].map(|rank| {
        let id = seed.create_child(PLANK, bench).unwrap();
        seed.put(id, OWNER, vec![Value::Entity(bench)]).unwrap();
        seed.put(id, RANK, vec![Value::UInt(rank)]).unwrap();
        seed.put(id, WIDTH, vec![Value::UInt(1)]).unwrap();
        id
    });
    let base = publish(&root, seed, 1);
    let mut cut = begin(base.clone(), 2);
    let curl = cut.targets(CURL, first).unwrap()[0];
    assert_eq!(cut.get(first, PLANE).unwrap().unwrap(), [Value::Bool(true)]);
    cut.put(first, WIDTH, vec![Value::UInt(0)]).unwrap();
    let (reader, field) = if same_plank {
        (first, CHECK)
    } else {
        (next, GUIDE)
    };
    cut.put(reader, field, vec![Value::Entity(curl)]).unwrap();
    let mut after = begin(publish(&base, cut, 2), 3);
    assert_eq!(
        after.get(first, PLANE).unwrap().unwrap(),
        [Value::Bool(false)]
    );
    assert_eq!(after.targets(CURL, first).unwrap(), [curl]);
    assert_eq!(
        after.get(first, INSPECT).unwrap().unwrap(),
        [Value::Bool(same_plank)]
    );
    assert_eq!(
        after.get(next, MEASURE).unwrap().unwrap(),
        [Value::UInt(if same_plank { 1 } else { 2 })]
    );
}

fn check_modes(same_plank: bool) {
    let parallel = ExecutionRequestPolicy::Automatic(8.try_into().unwrap());
    finish_cut(
        ExecutionRequestPolicy::Serial,
        Schedule::Authored,
        same_plank,
    );
    finish_cut(parallel, Schedule::Authored, same_plank);
}

#[test]
fn a_queued_measure_in_the_next_wave_waits_for_the_woken_planes_retirement() {
    check_modes(false);
}

#[test]
fn a_queued_inspection_in_the_same_wave_waits_for_the_woken_planes_retirement() {
    check_modes(true);
}

// The shared authored key blocks the second Measure (stage 0) until the
// first Plane (stage 1) runs. Its retirement must settle before that
// Measure reads the curl, even though the selected stage goes backwards.
#[test]
fn a_refined_prefix_finishes_the_prior_ranks_retirement_before_restarting_stage_zero() {
    finish_cut(
        ExecutionRequestPolicy::Automatic(4.try_into().unwrap()),
        Schedule::Refined,
        false,
    );
}
