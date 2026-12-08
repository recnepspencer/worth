//! Publish one relational commit through the real Directory Home and crash
//! either inside a provisional chunk write or after acknowledgment.

use std::{num::NonZeroU64, path::Path};

use worth_relational::facade::{
    identity::{KindId, PartitionId},
    symbols::ClientKey,
    transactions,
};
use worth_store::physical_runtime::certification::{MediaFaultDirective, MediaOperationRole};

use worth_query_testkit_application_oracle::facade::home_opening;
mod invariant;

fn home_request(location: &Path) -> worth_store_application::ApplicationHomeRequest {
    use worth_relational::facade::runtime::CustomInvariantRegistration;
    let builder = crate::workload::runtime_builder(crate::schema_transition::SOURCE)
        .custom_invariant(CustomInvariantRegistration::new(invariant::SeedLinks).unwrap());
    home_opening::request(location, builder)
}

fn open(
    location: &Path,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<worth_store_application::ReadmittedApplicationHome, home_opening::HomeOpeningRefused> {
    home_opening::open(home_request(location), execution)
}
use crate::publication_refusals::{create, main};

// The complete commit exceeds 40 MiB while its independently aligned
// region pages remain below their physical publication budget.
const FIELD_BYTES: usize = 256 << 10;
const RELATIONS: usize = 168;
const CRASH_DIRECTORY: &str = "WORTH_LARGE_COMMIT_CRASH_DIRECTORY";
const CRASH_PHASE: &str = "WORTH_LARGE_COMMIT_CRASH_PHASE";
const CRASH_EXIT: i32 = 86;

fn entity(key: &str) -> transactions::MutationIntent {
    transactions::MutationIntent::Create(transactions::CreateIntent::Entity(
        transactions::EntitySpec {
            partition_id: PartitionId::main(),
            kind_id: KindId(1),
            client_key: ClientKey::raw(key),
            fields: crate::batches::field_patch("name", key),
        },
    ))
}

fn seed() -> transactions::WorkerIntentBatch {
    let created = |key: &str| {
        transactions::EntityReference::Created(transactions::CreatedEntityRef {
            partition_id: PartitionId::main(),
            kind_id: KindId(1),
            client_key: ClientKey::raw(key),
        })
    };
    (0..RELATIONS).fold(
        transactions::WorkerIntentBatch::new("large-related-seed").push(entity("root")),
        |batch, ordinal| {
            let mut state = (ordinal as u64) + 1;
            let label: String = (0..FIELD_BYTES)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    char::from(b'a' + (state % 26) as u8)
                })
                .collect();
            let target = format!("large-target-{ordinal}");
            batch
                .push(entity(&target))
                .push(transactions::MutationIntent::Create(
                    transactions::CreateIntent::Relation(transactions::RelationSpec {
                        partition_id: PartitionId::main(),
                        kind_id: KindId(2),
                        client_key: ClientKey::raw(format!("large-relation-{ordinal}")),
                        source: created("root"),
                        target: created(&target),
                        fields: crate::batches::field_patch("label", &label),
                    }),
                ))
        },
    )
}

fn crash(location: &Path, mid_chunk: bool) -> ! {
    let request = crate::workload::serial_request();
    let execution = worth_execution::ExecutionRequest::serial(&request);
    let batch = seed();
    if mid_chunk {
        let gate = worth_store::physical_runtime::FilesystemMediaAdmission::certification(
            worth_store::physical_runtime::FilesystemAccessPosture::CoordinatedServiceAccount,
        )
        .fault_schedule_authority()
        .pause_gate();
        let fault = (
            MediaOperationRole::PositionedWrite,
            NonZeroU64::MIN,
            MediaFaultDirective::AllowPrefixThenPause {
                bytes: 128,
                gate: gate.clone(),
            },
        );
        let media = crate::media_faults::FaultedMedia::admit(&[fault])
            .expect("a partial positioned write can be parked");
        let home =
            home_opening::open_with_media(home_request(location), media.admission, &execution)
                .expect("Directory Home before the chunked transaction");
        crate::media_faults::arm(&media.activations);
        std::thread::scope(|scope| {
            let worker = scope.spawn(move || {
                let request = crate::workload::serial_request();
                let execution = worth_execution::ExecutionRequest::serial(&request);
                crate::workload::commit(home.relational().runtime(), &execution, &main(), batch)
                    .map(|_| ())
            });
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            while gate.reached_context().is_none() {
                if worker.is_finished() {
                    panic!(
                        "the chunk write was never parked: {:?}",
                        worker.join().unwrap()
                    );
                }
                if std::time::Instant::now() >= deadline {
                    gate.release();
                    panic!("the chunk write missed its pause deadline");
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            std::process::exit(CRASH_EXIT);
        })
    } else {
        let home = open(location, &execution).expect("Directory Home before large commit");
        let result =
            crate::workload::commit(home.relational().runtime(), &execution, &main(), batch)
                .expect("the large relational commit lands");
        assert_eq!(result.changed_records.len(), 2 * RELATIONS + 1);
        let evaluated = result
            .semantic_result()
            .validation()
            .iter()
            .any(|validation| {
                validation.decisions.iter().any(|decision| {
                    decision.rule
                        == worth_relational::facade::runtime::InvariantReportedRule::Custom(
                            invariant::identity(),
                        )
                })
            });
        assert!(evaluated, "the commit records its installed seed invariant");
        let artifacts = crate::workload::artifacts_of(&execution, home.relational().runtime());
        assert_eq!(artifacts.len(), 2);
        assert!(
            artifacts[1].len() > 40 << 20,
            "stored commit was {} bytes",
            artifacts[1].len()
        );
        std::fs::write(location.with_extension("acknowledged"), &artifacts[1]).unwrap();
        // Keep the live owner through the crash, without closing/checkpointing.
        std::process::exit(CRASH_EXIT);
    }
}

#[test]
fn a_crashed_large_commit_recovers_entirely_or_leaves_the_original_head() {
    if let Some(location) = std::env::var_os(CRASH_DIRECTORY) {
        crash(
            Path::new(&location),
            std::env::var(CRASH_PHASE).unwrap() == "chunk",
        );
    }
    let (_, module) = module_path!().split_once("::").unwrap();
    let test =
        format!("{module}::a_crashed_large_commit_recovers_entirely_or_leaves_the_original_head");
    let request = crate::workload::serial_request();
    let execution = worth_execution::ExecutionRequest::serial(&request);
    for phase in ["acknowledged", "chunk"] {
        let directory = tempfile::tempdir().unwrap();
        let location = directory.path().join("home");
        let prior = open(&location, &execution).expect("prior home");
        create(&prior, 0, &execution);
        let prior_bytes = crate::workload::artifacts_of(&execution, prior.relational().runtime());
        prior.close(&execution);
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &test, "--nocapture"])
            .env(CRASH_DIRECTORY, &location)
            .env(CRASH_PHASE, phase)
            .output()
            .unwrap();
        assert_eq!(
            child.status.code(),
            Some(CRASH_EXIT),
            "{phase}: {}\n{}",
            String::from_utf8_lossy(&child.stdout),
            String::from_utf8_lossy(&child.stderr)
        );
        let home = open(&location, &execution).expect("cold recovery");
        let actual = crate::workload::artifacts_of(&execution, home.relational().runtime());
        assert!(actual.starts_with(&prior_bytes));
        if phase == "chunk" {
            assert_eq!(
                actual.len(),
                prior_bytes.len(),
                "a partial commit reached the journal"
            );
        } else {
            let expected = std::fs::read(location.with_extension("acknowledged")).unwrap();
            assert_eq!(actual.len(), prior_bytes.len() + 1);
            assert!(
                actual.last() == Some(&expected),
                "cold replay changed the canonical bytes"
            );
        }
        let closed = home.close(&execution);
        assert!(matches!(
            closed,
            worth_store_application::ApplicationHomeCloseOutcome::Closed { .. }
        ));
    }
}

#[test]
fn selected_checkpoint_reopens_the_original_large_commit() {
    use worth_query_testkit_application_oracle::facade::world_home;
    let request = crate::workload::serial_request();
    let execution = worth_execution::ExecutionRequest::serial(&request);
    let directory = tempfile::tempdir().unwrap();
    let location = directory.path().join("home");
    let world = world_home::open(home_request(&location), &execution).expect("World Home");
    drop(world.bootstrap_root(&execution));
    let runtime = world.home.relational().runtime();
    let published = crate::workload::commit(runtime, &execution, &main(), seed())
        .expect("large relational commit");
    runtime
        .snapshots()
        .release_snapshot(&published.snapshot)
        .unwrap();
    let expected = crate::workload::artifacts_of(&execution, runtime);
    assert!(expected.last().unwrap().len() > 40 << 20);
    world.home.checkpoint(&execution).unwrap_or_else(|cause| {
        use worth_store::physical_runtime::AnchoredRecordPublicationFailure;
        if let worth_store_application::ApplicationHomeCheckpointDenial::Publication(
            AnchoredRecordPublicationFailure::OwnedPublication(failure),
        ) = &cause
        {
            panic!("World checkpoint publication: {:?}", failure.cause());
        }
        panic!("World Home checkpoints a large canonical frame: {cause:?}");
    });
    let selected = crate::workload::artifacts_of(&execution, runtime);
    assert!(
        expected == selected,
        "checkpoint selection changed the original frames"
    );
    crate::durable_run::world::close(world, &execution);

    let reopened =
        world_home::open(home_request(&location), &execution).expect("World checkpoint recovery");
    let actual = crate::workload::artifacts_of(&execution, reopened.home.relational().runtime());
    assert!(
        actual == expected,
        "cold checkpoint recovery changed the original frames"
    );
    crate::durable_run::world::close(reopened, &execution);
}
