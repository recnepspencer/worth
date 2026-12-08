//! Read-work accounting through exact pins on a reopened Directory Home.
use std::{collections::BTreeSet, num::NonZeroUsize, sync::Arc};

use worth_execution::{
    CancellationToken, ExecutionRequest, ExecutionResourceLease, LeaseRequest, ReadWork,
    WorkLedgerSink,
};
use worth_foundational::facade::{
    AspectFieldLocator, AspectKey, AspectValue, CanonicalFieldPath, DeterminismContract,
    ExecutionBudget, ExecutionPosture, ExecutionRequestPolicy, FieldKey, InternedString,
    LocatorAuthority,
};
use worth_query_testkit_application_oracle::facade::world_home::WorldHomeFixture;
use worth_relational::facade::{
    history::BranchId,
    identity::{EntityId, KindId, RelationId},
    runtime::{ProjectionAspectScope, RelationalPinnedRead},
    transactions::RecordRef,
};

fn measured(read: impl FnOnce(&ExecutionRequest<'_, '_>)) -> ReadWork {
    let sink = Arc::new(WorkLedgerSink::default());
    let lease = ExecutionResourceLease::serial(LeaseRequest {
        policy: ExecutionRequestPolicy::new(
            ExecutionPosture::Automatic,
            DeterminismContract::CanonicalBitwise,
            ExecutionBudget::new(NonZeroUsize::MIN, None, Some(1_000_000)),
        ),
        cancellation: CancellationToken::new(),
        deadline: None,
    })
    .unwrap()
    .with_work_ledger(Arc::clone(&sink));
    read(&ExecutionRequest::leased(&lease));
    sink.read_work()
}

struct DirectoryReadFixture {
    pin: RelationalPinnedRead,
    home: WorldHomeFixture,
    _directory: tempfile::TempDir,
    entity: EntityId,
    target: EntityId,
    relation: RelationId,
}

impl DirectoryReadFixture {
    fn member_reads(&self) -> u64 {
        self.home
            .home
            .relational()
            .cold_storage_reads()
            .member_reads
    }
}

fn retained_fixture() -> DirectoryReadFixture {
    let directory = tempfile::tempdir().unwrap();
    let host = crate::workload::serial_request();
    let request = &ExecutionRequest::serial(&host);
    let home = super::coupled_home::workload(directory.path(), true, request);
    let branch = BranchId("main".into());
    let runtime = home.home.relational().runtime();
    let commit = |batch| {
        let committed = crate::workload::commit(runtime, request, &branch, batch).unwrap();
        runtime
            .snapshots()
            .release_snapshot(&committed.snapshot)
            .unwrap();
        committed.changed_records.first().cloned().unwrap()
    };
    let RecordRef::Entity(entity) = commit(crate::batches::create(0)) else {
        panic!("the first seed creates an entity");
    };
    let RecordRef::Entity(target) = commit(crate::batches::create(1)) else {
        panic!("the second seed creates an entity");
    };
    let RecordRef::Relation(relation) = commit(crate::batches::relate(entity, target, 2)) else {
        panic!("the edge seed creates a relation");
    };
    home.home.checkpoint(request).unwrap();
    crate::durable_run::world::close(home, request);

    let home = super::coupled_home::workload(directory.path(), false, request);
    let runtime = home.home.relational().runtime();
    let (_, basis) = runtime
        .observe_branch(&runtime.main_branch_identity())
        .unwrap();
    let snapshot = runtime
        .snapshots()
        .snapshot_for_observation(&basis.observation())
        .unwrap();
    let pin = runtime
        .read_truth()
        .pin_read_capability(&snapshot, &[], request)
        .unwrap();
    runtime.snapshots().release_snapshot(&snapshot).unwrap();
    DirectoryReadFixture {
        pin,
        home,
        _directory: directory,
        entity,
        target,
        relation,
    }
}

#[test]
fn resident_entity_projection_counts_each_point_probe_on_the_same_pin() {
    let fixture = retained_fixture();
    let pin = &fixture.pin;
    let view = pin.project_read();
    let name = AspectKey::new("name").unwrap();
    let cold_reads = fixture.member_reads();
    measured(|execution| {
        assert!(view
            .read_entity_aspect_version(execution, fixture.entity, &name)
            .unwrap()
            .flatten()
            .is_some());
    });
    let resident_reads = fixture.member_reads();
    assert!(resident_reads > cold_reads);

    let work = measured(|execution| {
        for entity in [fixture.entity, fixture.target] {
            let observed = view
                .entity_record_with_projection_scope(
                    execution,
                    entity,
                    ProjectionAspectScope::empty(),
                    |record| Some(record.entity_id()),
                )
                .unwrap();
            assert_eq!(observed, Some(entity));
        }
    });
    assert_eq!(fixture.member_reads(), resident_reads);
    assert_eq!(
        work,
        ReadWork {
            record_probes: 2,
            ..ReadWork::default()
        }
    );
}

#[test]
fn guarded_frontier_counts_matching_and_rejected_record_probes_once() {
    let fixture = retained_fixture();
    let pin = &fixture.pin;
    let locator = AspectFieldLocator::new(
        LocatorAuthority::Authoritative,
        AspectKey::new("name").unwrap(),
        CanonicalFieldPath::single(FieldKey::new("name").unwrap()),
    );
    let work = measured(|execution| {
        let result = pin
            .bounded_entity_field_equals_for_frontier(
                execution,
                &BTreeSet::from([fixture.entity, fixture.target]),
                KindId(1),
                &locator,
                &AspectValue::String(InternedString::Raw("entity-0".into())),
                Some(3),
            )
            .unwrap();
        assert_eq!(
            result.matching_entity_ids(),
            &BTreeSet::from([fixture.entity])
        );
    });
    assert_eq!(
        work,
        ReadWork {
            record_probes: 2,
            ..ReadWork::default()
        }
    );
}

#[test]
fn entity_and_relation_aspect_versions_each_count_a_record_probe() {
    let fixture = retained_fixture();
    let pin = &fixture.pin;
    let view = pin.project_read();
    let entity = measured(|execution| {
        assert!(view
            .read_entity_aspect_version(execution, fixture.entity, &AspectKey::new("name").unwrap())
            .unwrap()
            .flatten()
            .is_some());
    });
    let relation = measured(|execution| {
        assert!(pin
            .read_relation_aspect_version(
                execution,
                fixture.relation,
                &AspectKey::new("label").unwrap()
            )
            .unwrap()
            .flatten()
            .is_some());
    });
    let point = ReadWork {
        record_probes: 1,
        ..ReadWork::default()
    };
    assert_eq!(entity, point);
    assert_eq!(relation, point);
}

#[test]
fn cold_and_resident_adjacency_reads_count_each_edge_once() {
    let fixture = retained_fixture();
    let pin = &fixture.pin;
    let view = pin.project_read();
    let frontier = BTreeSet::from([fixture.entity]);
    let cold_reads = fixture.member_reads();
    let cold = measured(|execution| {
        let rows = view
            .outgoing_relations_of_kind(execution, fixture.entity, KindId(2))
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].relation_id, fixture.relation);
    });
    let resident_reads = fixture.member_reads();
    assert!(resident_reads > cold_reads);
    let warm = measured(|execution| {
        let rows = view
            .outgoing_relations_of_kind(execution, fixture.entity, KindId(2))
            .unwrap();
        assert_eq!(rows[0].relation_id, fixture.relation);
    });
    let frontier = measured(|execution| {
        let rows = view
            .bounded_outgoing_relations_for_frontier(execution, &frontier, KindId(2), Some(8))
            .unwrap()
            .unwrap();
        assert_eq!(rows.into_records()[0].relation_id, fixture.relation);
    });
    let one_edge = ReadWork {
        adjacency_entries: 1,
        ..ReadWork::default()
    };
    assert_eq!(cold, one_edge);
    assert_eq!(warm, one_edge);
    assert_eq!(frontier, one_edge);
    assert_eq!(fixture.member_reads(), resident_reads);
}

#[test]
fn kind_scan_counts_candidates_without_charging_cold_slot_borrows_as_probes() {
    let fixture = retained_fixture();
    let pin = &fixture.pin;
    let view = pin.project_read();
    let scan = |execution: &ExecutionRequest<'_, '_>| {
        let result = view
            .bounded_entities_of_kind(execution, KindId(1), 8)
            .unwrap()
            .unwrap();
        let found: BTreeSet<_> = result.records().iter().map(|row| row.entity_id).collect();
        assert_eq!(found, BTreeSet::from([fixture.entity, fixture.target]));
    };
    let cold_reads = fixture.member_reads();
    let cold = measured(scan);
    assert!(fixture.member_reads() > cold_reads);
    measured(|execution| {
        assert!(view
            .read_entity_aspect_version(execution, fixture.entity, &AspectKey::new("name").unwrap())
            .unwrap()
            .flatten()
            .is_some());
    });
    let resident_reads = fixture.member_reads();
    let warm = measured(scan);
    assert_eq!(fixture.member_reads(), resident_reads);
    let two_candidates = ReadWork {
        scan_entries: 2,
        ..ReadWork::default()
    };
    assert_eq!(cold, two_candidates);
    assert_eq!(warm, two_candidates);
}
