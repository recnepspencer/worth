//! A source-symbol workload over the actual Directory World Home: each symbol
//! is one entity whose `name` field carries its source text.
use sha2::{Digest, Sha256};
use std::path::Path;
use std::time::Instant;
use worth_execution::ExecutionRequest;
use worth_query_testkit_application_oracle::facade::{home_opening, world_home};
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::{EntityId, KindId, PartitionId};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::symbols::ClientKey;
use worth_relational::facade::transactions::{
    CreateIntent, EntityMutationIntent, EntitySpec, MutationIntent, TransactionCommitError,
    UpdateEntityFieldsIntent, WorkerIntentBatch,
};

pub(super) type WorldHome = world_home::WorldHomeFixture;

/// Open (or reopen) the Directory World Home at `location`.
pub(super) fn open(
    location: &Path,
    bootstrap: bool,
    execution: &ExecutionRequest<'_, '_>,
) -> WorldHome {
    let builder = crate::workload::runtime_builder(crate::schema_transition::SOURCE);
    let home = world_home::open(home_opening::request(location, builder), execution)
        .unwrap_or_else(|refused| panic!("open Directory Home: {refused:?}"));
    if bootstrap {
        drop(home.bootstrap_root(execution));
    }
    home
}

/// `bytes` of source text for one revision of one symbol.
fn source(symbol: usize, revision: usize, bytes: usize) -> String {
    let line = format!("fn symbol_{symbol}_r{revision}() {{ /* body */ }}\n");
    let mut text = String::with_capacity(bytes + line.len());
    while text.len() < bytes {
        text.push_str(&line);
    }
    text
}

/// One commit creating symbols `symbols` with `bytes` of source each.
pub(super) fn import(symbols: std::ops::Range<usize>, bytes: usize) -> WorkerIntentBatch {
    let label = format!("import-{}", symbols.start);
    symbols.fold(WorkerIntentBatch::new(label), |batch, symbol| {
        let key = format!("symbol-{symbol}");
        batch.push(MutationIntent::Create(CreateIntent::Entity(EntitySpec {
            partition_id: PartitionId::main(),
            kind_id: KindId(1),
            client_key: ClientKey::raw(&key),
            fields: crate::batches::field_patch("name", &source(symbol, 0, bytes)),
        })))
    })
}

/// One commit rewriting each `(symbol, entity)` at revision `step + 1`.
pub(super) fn delta(step: usize, symbols: &[(usize, EntityId)], bytes: usize) -> WorkerIntentBatch {
    let batch = WorkerIntentBatch::new(format!("delta-{step}"));
    symbols.iter().fold(batch, |batch, (symbol, entity_id)| {
        let fields = crate::batches::field_patch("name", &source(*symbol, step + 1, bytes));
        batch.push(MutationIntent::Entity(EntityMutationIntent::UpdateFields(
            UpdateEntityFieldsIntent {
                entity_id: *entity_id,
                fields: fields.into(),
            },
        )))
    })
}

/// Commit `batch` on `branch`, returning the entities it created.
pub(super) fn commit(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    branch: &BranchId,
    batch: WorkerIntentBatch,
) -> Result<Vec<EntityId>, TransactionCommitError> {
    let done = crate::workload::commit(runtime, execution, branch, batch)?;
    runtime
        .snapshots()
        .release_snapshot(&done.snapshot)
        .unwrap();
    Ok(super::super::Committed {
        records: done.changed_records.clone(),
    }
    .entities())
}

/// One digest per read value of `entities` at the head of `branch`.
pub(super) fn digests(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    branch: &BranchId,
    entities: &[EntityId],
) -> Vec<[u8; 32]> {
    let (_, basis) = runtime
        .observe_branch(&runtime.branch_identity(branch).unwrap())
        .unwrap();
    let mut transaction = runtime
        .begin_branch_transaction(
            &basis,
            worth_relational::facade::mvcc::RelationalTransactionIntent::ordinary(),
        )
        .unwrap();
    entities
        .iter()
        .map(|entity| {
            let read = transaction.read_entity(execution, *entity).unwrap();
            let value = read.effective().expect("every accepted symbol stays live");
            Sha256::digest(format!("{value:?}").as_bytes()).into()
        })
        .collect()
}

/// Bytes of the Home's WAL family directory.
pub(super) fn wal_bytes(location: &Path) -> u64 {
    std::fs::read_dir(location.join("families").join("wal"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.metadata().ok().filter(|meta| meta.is_file()))
        .map(|meta| meta.len())
        .sum()
}

/// A checkpoint refusal with an owned publication's retained cause shown.
pub(super) fn describe(
    denial: &worth_store_application::ApplicationHomeCheckpointDenial,
) -> String {
    use worth_store::physical_runtime::AnchoredRecordPublicationFailure as Failure;
    use worth_store_application::ApplicationHomeCheckpointDenial as Denial;
    match denial {
        Denial::Publication(Failure::OwnedPublication(custody)) => {
            format!("OwnedPublication {{ cause: {:?} }}", custody.cause())
        }
        Denial::RecoveryRequired(recovery) => match recovery.physical_terminal() {
            Some(terminal) => {
                use worth_store::physical_runtime::PhysicalMutationOutcome as Outcome;
                let outcome = match terminal.outcome() {
                    Outcome::Completed(_) => "Completed".to_owned(),
                    Outcome::ProvenNoEffect(fate) => {
                        format!(
                            "ProvenNoEffect({:?}, {:?})",
                            fate.cause(),
                            fate.admission_detail()
                        )
                    }
                    Outcome::Indeterminate(fate) => format!(
                        "Indeterminate({:?}, {} effects)",
                        fate.stage(),
                        fate.completed_effect_count()
                    ),
                };
                format!(
                    "RecoveryRequired {{ outcome: {outcome}, settlement: {:?} }}",
                    terminal.settlement_failure()
                )
            }
            None => format!("{recovery:?}"),
        },
        other => format!("{other:?}"),
    }
}

/// Run `step`, reporting its wall time under `what`.
pub(super) fn timed<T>(what: &str, step: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let value = step();
    eprintln!("issue-423 {what}: {:.2?}", start.elapsed());
    value
}
