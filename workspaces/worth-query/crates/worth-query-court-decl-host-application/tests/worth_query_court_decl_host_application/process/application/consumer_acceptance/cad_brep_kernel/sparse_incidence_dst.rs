//! Deterministic live Directory exercises across cold and fully hydrated Homes.
use super::super::{commit, create_record, read_entity, WorldHome};
use super::{import_budget, RELATION_KIND};
use crate::workload::{self, Xorshift};
use serde_json::{json, Value};
use std::path::Path;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{
    AspectValue, ContractValidatedAspectValueView, ContractValidationInput, InternedString,
    PortableAspectContractBasis, PortableAspectPatchOperation, PortableRecordAspectPatch,
};
use worth_relational::facade::config::ResidencyBudget;
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::{EntityId, RelationId};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::transactions::{
    ApplyRelationAspectPatchIntent, DeleteRelationIntent, MutationIntent, RecordRef,
    RelationMutationIntent, WorkerIntentBatch,
};

mod independent_homes;
use independent_homes::{assert_artifacts, open};

const PARTITION_ROWS: usize = 768;
const SEEDS: u64 = 256;

pub(super) fn incidence_budget() -> ResidencyBudget {
    ResidencyBudget {
        head_working_set_bytes: 512 * 1024,
        historical_working_set_bytes: 512 * 1024,
        max_in_flight_fill_bytes: 512 * 1024,
        streaming_window_bytes: 32 * 1024,
    }
}

fn initialize(path: &Path, execution: &ExecutionRequest<'_, '_>) -> (Vec<EntityId>, Vec<EntityId>) {
    let home = open(path, import_budget(), true, execution);
    let runtime = home.home.relational().runtime();
    let branch = BranchId("main".into());
    let region = |partition, first| {
        let mut ids = Vec::new();
        for group in 0..4 {
            let mut batch = WorkerIntentBatch::new("seed placement group");
            for row in 0..PARTITION_ROWS / 4 {
                let index = first + group * PARTITION_ROWS / 4 + row;
                batch
                    .intents
                    .extend(create_record(index, partition, 0).intents);
            }
            ids.extend(commit(runtime, execution, &branch, batch).entities());
        }
        ids
    };
    let sources = region(3, 1_000);
    let targets = region(4, 2_000);
    for group in 0..4 {
        let mut batch = WorkerIntentBatch::new("seed relation region");
        let start = group * PARTITION_ROWS / 4;
        for row in start..start + PARTITION_ROWS / 4 {
            batch
                .intents
                .extend(crate::batches::relate(sources[row], targets[row], row).intents);
        }
        commit(runtime, execution, &branch, batch);
    }
    home.home.checkpoint(execution).unwrap();
    crate::durable_run::world::close(home, execution);
    (sources, targets)
}

pub(super) fn update(id: RelationId, label: usize) -> WorkerIntentBatch {
    let contract = crate::batches::string_contract("label");
    let aspect_patch = PortableRecordAspectPatch::new([PortableAspectPatchOperation::SetWhole {
        basis: PortableAspectContractBasis::from_contract(&contract),
        value: ContractValidationInput::Scalar(AspectValue::String(format!("link-{label}").into())),
    }]);
    WorkerIntentBatch::new("update incidence label").push(MutationIntent::Relation(
        RelationMutationIntent::ApplyAspectPatch(ApplyRelationAspectPatchIntent {
            relation_id: id,
            aspect_patch,
        }),
    ))
}

fn delete(id: RelationId) -> WorkerIntentBatch {
    WorkerIntentBatch::new("delete incidence").push(MutationIntent::Relation(
        RelationMutationIntent::Delete(DeleteRelationIntent { relation_id: id }),
    ))
}

#[derive(Clone, Copy)]
struct Operation {
    source: EntityId,
    target: EntityId,
    marker: usize,
    revised: usize,
    reopen_before_delete: bool,
}

fn hydrate(runtime: &RelationalRuntime, execution: &ExecutionRequest<'_, '_>) {
    let (_, basis) = runtime
        .observe_branch(&runtime.main_branch_identity())
        .unwrap();
    runtime
        .read_truth()
        .read_observation(execution, &basis.observation())
        .unwrap()
        .unwrap();
}

fn label(
    runtime: &RelationalRuntime,
    state: &worth_foundational::facade::AuthoritativeRecordAspectState,
) -> usize {
    let aspect = state.get(&crate::batches::aspect_key("label")).unwrap();
    let value = match aspect.view() {
        ContractValidatedAspectValueView::Scalar(value) => value,
        ContractValidatedAspectValueView::Struct(fields) => {
            fields.get(&crate::batches::field_key("label")).unwrap()
        }
    };
    let AspectValue::String(text) = value else {
        panic!("relation label must be text")
    };
    let symbols = runtime.observe_resident_symbol_dictionary();
    let text = match text {
        InternedString::Raw(text) => text.as_ref(),
        InternedString::Stored(text) => text.as_str(),
        InternedString::Symbol(id) => symbols.resolve(*id).unwrap(),
    };
    text.strip_prefix("link-").unwrap().parse().unwrap()
}

#[derive(Debug, PartialEq, Eq)]
struct Observation {
    trace: Value,
    records: Vec<u8>,
}

fn observe(
    home: &WorldHome,
    execution: &ExecutionRequest<'_, '_>,
    operation: Operation,
    id: RelationId,
    action: &str,
    input: usize,
) -> Observation {
    let runtime = home.home.relational().runtime();
    let (_, basis) = runtime
        .observe_branch(&runtime.main_branch_identity())
        .unwrap();
    let observation = basis.observation();
    let view = runtime
        .read_truth()
        .project_observation(&observation)
        .unwrap();
    let outgoing = view
        .bounded_outgoing_relations_of_kind(execution, operation.source, RELATION_KIND, None)
        .unwrap()
        .unwrap()
        .into_records();
    let incoming = view
        .bounded_incoming_relations_of_kind(execution, operation.target, RELATION_KIND, None)
        .unwrap()
        .unwrap()
        .into_records();
    let mut tx = runtime
        .begin_branch_transaction(
            &basis,
            worth_relational::facade::mvcc::RelationalTransactionIntent::ordinary(),
        )
        .unwrap();
    let relation = tx.read_relation(execution, id).unwrap();
    let row = relation
        .effective()
        .filter(|record| {
            record.lifecycle == worth_relational::facade::storage::RecordLifecycleState::Live
        })
        .map(|record| label(runtime, record.authoritative_aspect_state.as_ref().unwrap()));
    let trace = json!({
        "operation": action,
        "relation": id.slot_index(),
        "source": operation.source.slot_index(),
        "target": operation.target.slot_index(),
        "input": input,
        "row": row.map_or(-1, |value| value as i64),
        "outgoing": outgoing.iter().any(|record| record.relation_id == id),
        "incoming": incoming.iter().any(|record| record.relation_id == id),
    });
    Observation {
        trace,
        records: serde_json::to_vec(&(relation.base(), outgoing, incoming)).unwrap(),
    }
}

fn reopen(path: &Path, home: WorldHome, execution: &ExecutionRequest<'_, '_>) -> WorldHome {
    home.home.checkpoint(execution).unwrap();
    crate::durable_run::world::close(home, execution);
    open(path, incidence_budget(), false, execution)
}

/// Resolve plan validation reads on the selected basis before allocating
/// records in either Home. The plan preview itself holds sparse custody.
fn commit_planned(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    branch: &BranchId,
    batch: WorkerIntentBatch,
) -> Vec<RecordRef> {
    let (_, basis) = runtime
        .observe_branch(&runtime.branch_identity(branch).unwrap())
        .unwrap();
    let mut transaction = runtime
        .begin_branch_transaction(
            &basis,
            worth_relational::facade::mvcc::RelationalTransactionIntent::ordinary(),
        )
        .unwrap();
    transaction
        .push_batch(batch, execution.allocation_policy())
        .unwrap();
    transaction.prepare_merged_plan(execution, runtime).unwrap();
    let result = transaction.commit(execution, runtime).unwrap();
    runtime
        .snapshots()
        .release_snapshot(&result.snapshot)
        .unwrap();
    result.changed_records.clone()
}

fn run(
    cold_path: Option<&Path>,
    mut home: WorldHome,
    execution: &ExecutionRequest<'_, '_>,
    operation: Operation,
) -> (WorldHome, Vec<Observation>, String) {
    let branch = BranchId("main".into());
    let runtime = home.home.relational().runtime();
    let inserted = commit_planned(
        runtime,
        execution,
        &branch,
        crate::batches::relate(operation.source, operation.target, operation.marker),
    );
    let id = inserted
        .into_iter()
        .find_map(|record| match record {
            RecordRef::Relation(id) => Some(id),
            RecordRef::Entity(_) => None,
        })
        .expect("inserted relation");
    let mut trace = vec![observe(
        &home,
        execution,
        operation,
        id,
        "insert",
        operation.marker,
    )];
    let runtime = home.home.relational().runtime();
    let mut edit = update(id, operation.revised);
    edit.intents
        .extend(crate::batches::update(operation.source, operation.revised).intents);
    commit_planned(runtime, execution, &branch, edit);
    trace.push(observe(
        &home,
        execution,
        operation,
        id,
        "update",
        operation.revised,
    ));
    if operation.reopen_before_delete {
        if let Some(path) = cold_path {
            home = reopen(path, home, execution);
        }
        trace.push(observe(&home, execution, operation, id, "reopen", 0));
    }
    let runtime = home.home.relational().runtime();
    commit_planned(runtime, execution, &branch, delete(id));
    trace.push(observe(&home, execution, operation, id, "delete", 0));
    if !operation.reopen_before_delete {
        if let Some(path) = cold_path {
            home = reopen(path, home, execution);
        }
        trace.push(observe(&home, execution, operation, id, "reopen", 0));
    }
    let entity = read_entity(
        home.home.relational().runtime(),
        execution,
        &branch,
        operation.source,
    )
    .unwrap();
    (home, trace, entity)
}

fn trial(seeds: std::ops::RangeInclusive<u64>) -> Vec<Value> {
    let directory = tempfile::tempdir().unwrap();
    let request = workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let cold_path = directory.path().join("sparse");
    let warm_path = directory.path().join("hydrated");
    let (sources, targets) = initialize(&cold_path, &execution);
    assert_eq!(
        initialize(&warm_path, &execution),
        (sources.clone(), targets.clone())
    );
    let mut cold = open(&cold_path, incidence_budget(), false, &execution);
    let mut warm = open(&warm_path, import_budget(), false, &execution);
    hydrate(warm.home.relational().runtime(), &execution);
    let mut traces = vec![json!({})];
    let first_seed = *seeds.start();
    for seed in seeds {
        let mut random = Xorshift(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let source = random.index(sources.len());
        let target = (source + 1 + random.index(targets.len() - 1)) % targets.len();
        let operation = Operation {
            source: sources[source],
            target: targets[target],
            marker: 10_000 + seed as usize,
            revised: 20_000 + random.index(100_000),
            reopen_before_delete: random.next() & 1 != 0,
        };
        let (cold_next, observed, cold_entity) = run(Some(&cold_path), cold, &execution, operation);
        let (warm_next, expected, warm_entity) = run(None, warm, &execution, operation);
        for (cold, warm) in observed.iter().zip(&expected) {
            assert_eq!(
                cold.trace, warm.trace,
                "relation and adjacency parity at seed {seed}"
            );
            assert!(
                cold.records == warm.records,
                "record bytes differ at seed {seed}: {}\ncold: {}\nhydrated: {}",
                cold.trace,
                String::from_utf8_lossy(&cold.records),
                String::from_utf8_lossy(&warm.records)
            );
        }
        assert_eq!(cold_entity, warm_entity, "entity parity at seed {seed}");
        assert_eq!(
            observed[0].trace["row"], operation.marker,
            "insert at seed {seed}"
        );
        assert_eq!(
            observed[1].trace["row"], operation.revised,
            "field update at seed {seed}"
        );
        assert_eq!(
            observed.last().unwrap().trace["row"],
            -1,
            "delete at seed {seed}"
        );
        for Observation { trace, .. } in observed {
            let live = trace["row"] != -1;
            assert_eq!(trace["incoming"], live, "incoming endpoint at seed {seed}");
            assert_eq!(trace["outgoing"], live, "outgoing endpoint at seed {seed}");
            traces.push(trace);
        }
        cold = cold_next;
        warm = warm_next;
        if seed == first_seed {
            assert_artifacts(&execution, &cold, &warm);
        }
    }
    assert_artifacts(&execution, &cold, &warm);
    traces
}

#[test]
fn seeded_cold_incidence_matches_hydrated_directory_across_reopens() {
    // Each worker owns independent Directory Homes and uses serial execution.
    let traces = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..4)
            .map(|worker| {
                let first = 1 + worker * (SEEDS / 4);
                scope.spawn(move || trial(first..=first + SEEDS / 4 - 1))
            })
            .collect();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect::<Vec<_>>()
    });
    if let Some(output) = std::env::var_os("WORTH_SPARSE_INCIDENCE_ITF") {
        let output = Path::new(&output);
        std::fs::create_dir_all(output).unwrap();
        for (worker, states) in traces.into_iter().enumerate() {
            let trace = json!({ "#meta": { "format": "ITF" }, "vars": [
                "operation", "relation", "source", "target", "input", "row", "outgoing", "incoming"
            ], "states": states });
            std::fs::write(
                output.join(format!("incidence-{worker}.itf.json")),
                serde_json::to_vec(&trace).unwrap(),
            )
            .unwrap();
        }
    }
}
