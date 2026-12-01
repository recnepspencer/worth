//! WORTH CAD feature annotations: one oversized placement group of 768
//! unrelated annotation records, edited under a 128 KiB head working set by
//! an update, a create (a new head page, a grown chunk domain and a
//! live-membership change resealing the record directory) and an update of
//! the created record before any checkpoint (its superseded version lands on
//! a history row past the durable member's rows); a delete clones
//! its whole partition and refuses typed until it runs warm. Each
//! layered region's content commitment, composed from its page summaries,
//! must equal the one a whole readmission recomputes from all of its rows,
//! and every annotation reads back exactly as in a warm reference Home.
use super::super::{commit, create_record, open_profiled, read_entity, WorldHome};
use super::{import_budget, kernel_budget};
use worth_execution::ExecutionRequest;
use worth_relational::facade::config::{RelationalRuntimeProfile, ResidencyBudget};
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::transactions::{TransactionCommitError, WorkerIntentBatch};

const ANNOTATION_PARTITION: u32 = 6;
const ANNOTATIONS: usize = 768;

fn import(home: &WorldHome, execution: &ExecutionRequest<'_, '_>) -> Vec<EntityId> {
    let runtime = home.home.relational().runtime();
    let main = BranchId("main".into());
    let mut annotations = Vec::with_capacity(ANNOTATIONS);
    for group in 0..4 {
        let mut batch = WorkerIntentBatch::new(format!("cad-annotations-{group}"));
        for index in 0..ANNOTATIONS / 4 {
            let step = 20_000 + group * ANNOTATIONS + index;
            batch
                .intents
                .extend(create_record(step, ANNOTATION_PARTITION, 0).intents);
        }
        annotations.extend(commit(runtime, execution, &main, batch).entities());
    }
    annotations
}

/// Imports the group, then updates and creates one annotation under
/// `budget`. Under the tight budget a delete (whose commit clones its whole
/// partition to admit cascades) refuses typed and transient, releasing every
/// borrow; it then commits under the reference budget over the layered
/// region. Returns every annotation, the created one last.
fn run(
    location: &std::path::Path,
    budget: ResidencyBudget,
    tight: bool,
    execution: &ExecutionRequest<'_, '_>,
) -> Vec<EntityId> {
    let profile = RelationalRuntimeProfile::AiWorkflow;
    let main = BranchId("main".into());
    let mut annotations = {
        let home = open_profiled(location, import_budget(), profile, true, execution);
        let annotations = import(&home, execution);
        home.home.checkpoint(execution).unwrap();
        crate::durable_run::world::close(home, execution);
        annotations
    };
    let home = open_profiled(location, budget, profile, false, execution);
    let runtime = home.home.relational().runtime();
    commit(
        runtime,
        execution,
        &main,
        crate::batches::update(annotations[40], 3),
    );
    let created = commit(
        runtime,
        execution,
        &main,
        create_record(30_000, ANNOTATION_PARTITION, 0),
    )
    .entities();
    commit(
        runtime,
        execution,
        &main,
        crate::batches::update(created[0], 4),
    );
    assert!(
        read_entity(runtime, execution, &main, created[0])
            .is_some_and(|value| value.contains("renamed-4")),
        "the created record reads back updated before any checkpoint"
    );
    let pressure = runtime
        .inspect_what_happened()
        .residency_pressure()
        .unwrap();
    eprintln!("CAD annotation edits (tight: {tight}): {pressure:?}");
    if tight {
        assert!(
            pressure.head_resident_bytes <= budget.head_working_set_bytes
                && pressure.head_borrowed_bytes == 0,
            "update and create stay inside the head working set: {pressure:?}"
        );
        let refused = crate::workload::commit(
            runtime,
            execution,
            &main,
            crate::batches::delete(annotations[500]),
        )
        .expect_err("a delete clones its whole partition, which 128 KiB cannot admit");
        assert!(
            matches!(&refused, TransactionCommitError::Preparation { .. })
                && refused.detail().contains("MemoryExhausted"),
            "whole-region saturation refuses with transient MemoryExhausted: {refused:?}"
        );
        let pressure = runtime
            .inspect_what_happened()
            .residency_pressure()
            .unwrap();
        assert_eq!(
            pressure.head_borrowed_bytes, 0,
            "the refusal releases every borrow: {pressure:?}"
        );
    }
    home.home.checkpoint(execution).unwrap();
    crate::durable_run::world::close(home, execution);
    let home = open_profiled(location, import_budget(), profile, false, execution);
    commit(
        home.home.relational().runtime(),
        execution,
        &main,
        crate::batches::delete(annotations[500]),
    );
    home.home.checkpoint(execution).unwrap();
    crate::durable_run::world::close(home, execution);
    annotations.extend(created);
    annotations
}
fn read_all(
    home: &WorldHome,
    execution: &ExecutionRequest<'_, '_>,
    ids: &[EntityId],
) -> Vec<Option<String>> {
    let runtime = home.home.relational().runtime();
    let main = BranchId("main".into());
    ids.iter()
        .map(|id| read_entity(runtime, execution, &main, *id))
        .collect()
}

#[test]
fn cad_annotation_update_create_and_delete_layered_commitments_match_a_whole_recapture() {
    let dir = tempfile::tempdir().unwrap();
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let profile = RelationalRuntimeProfile::AiWorkflow;
    let annotations = run(&dir.path().join("tight"), kernel_budget(), true, &execution);
    let reference = run(
        &dir.path().join("reference"),
        import_budget(),
        false,
        &execution,
    );
    assert_eq!(
        annotations, reference,
        "both Homes allocate the same annotations"
    );

    let home = open_profiled(
        &dir.path().join("reference"),
        import_budget(),
        profile,
        false,
        &execution,
    );
    let expected = read_all(&home, &execution, &annotations);
    crate::durable_run::world::close(home, &execution);
    assert!(expected[500].is_none(), "the deleted annotation is gone");
    assert!(
        expected.last().unwrap().is_some(),
        "the created annotation exists"
    );

    // A whole readmission of the layered region recomputes its content
    // commitment from every row and refuses unless it equals the digest the
    // resealed page summaries compose to.
    let home = open_profiled(
        &dir.path().join("tight"),
        import_budget(),
        profile,
        false,
        &execution,
    );
    let runtime = home.home.relational().runtime();
    let (_, basis) = runtime
        .observe_branch(&runtime.main_branch_identity())
        .unwrap();
    runtime
        .read_truth()
        .read_observation(&execution, &basis.observation())
        .expect("every layered annotation leaf readmits whole")
        .expect("the observation basis is current");
    drop(basis);
    assert_eq!(read_all(&home, &execution, &annotations), expected);
    crate::durable_run::world::close(home, &execution);

    // The tight Home reopens under its own budget and still reads exactly.
    let home = open_profiled(
        &dir.path().join("tight"),
        kernel_budget(),
        profile,
        false,
        &execution,
    );
    let probes = [0, 40, 500, 767, ANNOTATIONS];
    let values = probes
        .iter()
        .map(|index| {
            read_entity(
                home.home.relational().runtime(),
                &execution,
                &BranchId("main".into()),
                annotations[*index],
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        values,
        probes
            .iter()
            .map(|index| expected[*index].clone())
            .collect::<Vec<_>>()
    );
    crate::durable_run::world::close(home, &execution);
}
