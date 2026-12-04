//! Isolates allocations in the real Query companion's Native preflight.
//! The surrounding Native writer still publishes and installs its effect.

use crate::domain_computation::primary_graph::output_lineage::invalidation::native_journey_tests::{
    currentness, field_fact, register, snapshot, write_batch, write_field, Arc, population_world,
    AspectFieldLocator, PositionedRelationalSnapshot, RelationalRuntime,
    OutputBindingIdentity, ProductCoordinate, RecordedSettlementIdentity, SemanticSource,
    SourceInvalidationOwner, SourceSettlementCurrentness,
};
use crate::COUNTED;
use stats_alloc::{Region, Stats};
use std::{fs::File, io::Write, sync::Mutex};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{AspectKey, FieldKey};
use worth_query_declaration::facade::application_schema::ApplicationSchemaBindingIdentity;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_contribution::request_execution::advancement::with_bootstrap_advancement_for_test;
use worth_query_execution::facade::domain_computation::{
    WorthQueryInvalidationResources, WorthQueryNativeMarkingPrecision, WorthQueryNativeMarkingWork,
    WorthQueryOperationScopeEntityBinding,
};
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::mvcc::{
    CompanionPreflightStop, PreparedPublicationCompanionEffect, PublicationCompanionPreflight,
    RelationalPublicationCompanion,
};
use worth_relational::facade::transactions::{planned_single_field_locator, WorkerIntentBatch};
use worth_testkit_relational::aspect_storage::publications::{
    changed_entities, release_test_commit_snapshot,
};
use worth_testkit_relational::{cold_recovery, durable_medium::TestDurableMedium, durable_publication};

#[derive(Debug)]
struct MeasuringCompanion {
    owner: SourceInvalidationOwner,
    last: Mutex<Option<Stats>>,
}

impl RelationalPublicationCompanion for MeasuringCompanion {
    fn prepare(
        &self,
        context: &mut PublicationCompanionPreflight<'_>,
    ) -> Result<PreparedPublicationCompanionEffect, CompanionPreflightStop> {
        let region = Region::new(COUNTED);
        let effect = self.owner.prepare(context)?;
        let measurement = region.change();
        *self.last.lock().unwrap() = Some(measurement);
        Ok(effect)
    }
}

#[derive(Clone, Copy, Debug)]
enum History {
    Live,
    Checkpointed,
    Reopened,
}

#[test]
fn marking_allocations_stay_local_with_unrelated_outputs_across_native_recovery() {
    let world = population_world::install(160);
    let schema = world
        .application
        .installed_schema_for_test()
        .binding_identity()
        .clone();
    let coordinate = world
        .application
        .with_host_advancement(|phase| {
            let request = phase.test_host_request_for_test();
            let selected = world.selected_product(&request);
            let (_, branch, _) = selected.into_parts_for_test();
            let observation = branch.observation_for_test();
            ProductCoordinate::new_for_test(
                observation.lifecycle_incarnation(),
                observation.reference_generation().get(),
            )
        })
        .expect("installed host request");
    let mut replay = std::env::var_os("WORTH_INVALIDATION_LEAN_REPLAY").map(|path| {
        let mut file = File::create(path).unwrap();
        writeln!(file, "import OutputInvalidation\nopen OutputInvalidation").unwrap();
        file
    });
    with_bootstrap_advancement_for_test(200_000_000, |phase| {
        let execution = phase.borrowed_request_for_test();
        for history in [History::Live, History::Checkpointed, History::Reopened] {
            let small = measure(&execution, &schema, coordinate, history, 16);
            let large = measure(&execution, &schema, coordinate, history, 160);
            println!(
                "{history:?}: 16 unrelated {:?}, 160 unrelated {:?}",
                small.cost, large.cost
            );
            assert_eq!(small.work, large.work, "{history:?} logical marking");
            assert!(small.cost.allocations > 0 && small.cost.bytes_allocated > 0);
            assert!(
                (large.cost.allocations + large.cost.reallocations) * 4
                    <= (small.cost.allocations + small.cost.reallocations) * 5
                    && large.cost.bytes_allocated * 4 <= small.cost.bytes_allocated * 5,
                "{history:?}: a tenfold unrelated population scaled marking allocations"
            );
            if let Some(file) = replay.as_mut() {
                replay_marking(file, 17, &small.marks);
                replay_marking(file, 161, &large.marks);
            }
        }
    });
}

struct Measurement {
    cost: Stats,
    work: WorthQueryNativeMarkingWork,
    marks: Vec<(usize, usize)>,
}

fn measure(
    execution: &ExecutionRequest<'_, '_>,
    schema: &ApplicationSchemaBindingIdentity,
    coordinate: ProductCoordinate,
    history: History,
    unrelated: usize,
) -> Measurement {
    let (runtime, medium, entities) = seeded_native_runtime(execution, history);
    let companion = Arc::new(MeasuringCompanion {
        owner: SourceInvalidationOwner::new(
            WorthQueryInvalidationResources::new(),
            runtime.runtime_instance_id(),
        ),
        last: Mutex::new(None),
    });
    let _subscription = runtime
        .publication_companion_port()
        .begin_required_registration()
        .unwrap()
        .activate(companion.clone())
        .unwrap();
    let locator = planned_single_field_locator(
        AspectKey::new("name").unwrap(),
        FieldKey::new("name").unwrap(),
    );
    // The first publication admits this runtime's fresh companion cell.
    write_field(
        execution,
        &runtime,
        entities[161],
        locator.clone(),
        "install-mark-cell",
    );
    let settlements = register_population(
        execution,
        schema,
        coordinate,
        &runtime,
        &companion.owner,
        &entities[..=unrelated],
        &locator,
    );

    if matches!(history, History::Checkpointed) {
        let (checkpoint, _) = cold_recovery::capture_external_checkpoint(execution, &runtime);
        assert!(checkpoint.covered_position().is_some());
        medium.file_checkpoint(checkpoint);
    }
    companion
        .last
        .lock()
        .unwrap()
        .take()
        .expect("initial publication reached the owner");
    write_field(execution, &runtime, entities[0], locator, "changed");
    let change = companion
        .last
        .lock()
        .unwrap()
        .take()
        .expect("update reached the measured owner");
    let (after_handle, after) = snapshot(&runtime);
    let (work, marks) = observe_marked_rows(&companion.owner, &after, &settlements);
    runtime.snapshots().release_snapshot(&after_handle).unwrap();
    Measurement {
        cost: change,
        work,
        marks,
    }
}

fn seeded_native_runtime(
    execution: &ExecutionRequest<'_, '_>,
    history: History,
) -> (RelationalRuntime, Arc<TestDurableMedium>, Vec<EntityId>) {
    let medium = TestDurableMedium::new();
    let mut runtime = durable_publication::durable_runtime(&medium);
    // Native data, touched keys and writers are the same at both scales.
    let mut batch = WorkerIntentBatch::new("mark population");
    batch.intents.extend(
        (0..162).flat_map(|i| durable_publication::batch_create(&format!("mark-{i:03}")).intents),
    );
    let created = write_batch(execution, &runtime, batch);
    let entities = changed_entities(&created);
    assert_eq!(entities.len(), 162);
    release_test_commit_snapshot(&runtime, &created);
    if matches!(history, History::Reopened) {
        let (checkpoint, source) = cold_recovery::capture_external_checkpoint(execution, &runtime);
        drop(runtime);
        runtime = cold_recovery::recover(
            execution,
            checkpoint,
            source,
            durable_publication::durable_runtime(&medium),
        );
        let residency = runtime
            .observe_branch_region_residency(
                runtime.main_branch_identity().branch_id(),
                entities[0].partition_id,
            )
            .expect("the reopened partition has a recovered residency record");
        assert_eq!(
            residency.head,
            worth_relational::facade::durability::RelationalRegionProbeStatus::Cold
        );
    }

    (runtime, medium, entities)
}

fn observe_marked_rows(
    owner: &SourceInvalidationOwner,
    after: &PositionedRelationalSnapshot,
    settlements: &[Arc<RecordedSettlementIdentity>],
) -> (WorthQueryNativeMarkingWork, Vec<(usize, usize)>) {
    let report = owner
        .native_marking_report_for_test(after)
        .unwrap()
        .unwrap();
    let WorthQueryNativeMarkingPrecision::Exact(work) = *report.precision_for_test() else {
        panic!("field change must deliver exact touched keys");
    };
    assert!(work.posting_key_lookups > 0 && work.marked_fact_ordinals > 0);
    let mut marks = Vec::new();
    for (row, identity) in settlements.iter().enumerate() {
        match currentness(owner, after, identity) {
            SourceSettlementCurrentness::Clean => assert_ne!(row, 0, "touched output"),
            SourceSettlementCurrentness::Dirty(ordinals) => {
                assert_eq!(row, 0, "an unrelated output was marked");
                assert_eq!(ordinals, im::OrdSet::unit(0));
                marks.extend(ordinals.iter().map(|ordinal| (row, *ordinal)));
            }
            _ => panic!("a directly observed output must be dirty or clean after exact delivery"),
        }
    }
    (work, marks)
}

fn register_population(
    execution: &ExecutionRequest<'_, '_>,
    schema: &ApplicationSchemaBindingIdentity,
    coordinate: ProductCoordinate,
    runtime: &RelationalRuntime,
    owner: &SourceInvalidationOwner,
    entities: &[EntityId],
    locator: &AspectFieldLocator,
) -> Vec<Arc<RecordedSettlementIdentity>> {
    let (handle, basis) = snapshot(runtime);
    let identities = entities
        .iter()
        .map(|&entity| {
            let source = SemanticSource::new_for_test(
                runtime.runtime_instance_id(),
                schema.clone(),
                WorthQueryOperationScopeEntityBinding::from_entity(entity),
                OutputBindingIdentity::declared_for_test("mark-allocation-court"),
            );
            let identity = RecordedSettlementIdentity::retain_for_test(&source, coordinate, 0);
            register(
                owner,
                identity.clone(),
                Arc::from([field_fact(
                    execution,
                    runtime,
                    &handle,
                    entity,
                    locator.clone(),
                )]),
                &basis,
                im::OrdSet::new(),
            );
            assert!(matches!(
                currentness(owner, &basis, &identity),
                SourceSettlementCurrentness::Clean
            ));
            identity
        })
        .collect();
    runtime.snapshots().release_snapshot(&handle).unwrap();
    identities
}

// Native fact keys are named by their fixture row, and the measured write
// selects row zero. The RHS contains only the observed Rust dirty ordinals.
fn replay_marking(file: &mut File, rows: usize, marks: &[(usize, usize)]) {
    let marks = marks
        .iter()
        .map(|(row, ordinal)| format!("({row}, {ordinal})"))
        .collect::<Vec<_>>()
        .join(", ");
    writeln!(
        file,
        "
example : (applyDelivery
  (settlementBucket ((List.range {rows}).map fun row => {{ basis := [(row, 0)], bound := [row] }}))
  (queryBucket []) ⟨⟨[], []⟩, 0⟩ (emitCommitChange ⟨some [[0]], []⟩)).marks.settlements =
    [{marks}] := by decide"
    )
    .unwrap();
}
