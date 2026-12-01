//! One canonical commit is one journal entry. A Directory Home admits entries
//! above the 16 MiB a default append batch holds, up to its 32 MiB canonical
//! commit limit. A larger commit is refused before any effect, by its own
//! size, and the Home keeps serving.

use worth_relational::facade::{durability, mvcc, transactions};

use crate::durable_run::open;
use crate::publication_refusals::{assert_published_nothing, create, main};

const DEFAULT_APPEND_BATCH_BYTES: usize = 16 << 20;
const CANONICAL_COMMIT_LIMIT_BYTES: u64 = 32 << 20;
const FIELD_BYTES: usize = 1 << 20;

/// Create `count` entities in one transaction, each named by a mebibyte no
/// other name shares, so no shared payload is stored once for several.
fn create_large(count: usize) -> transactions::WorkerIntentBatch {
    (0..count).fold(
        transactions::WorkerIntentBatch::new(format!("create-{count}-large")),
        |batch, ordinal| {
            let name: String = (0..FIELD_BYTES / 16)
                .map(|block| format!("{ordinal:04x}{block:012x}"))
                .collect();
            batch.push(transactions::MutationIntent::Create(
                transactions::CreateIntent::Entity(transactions::EntitySpec {
                    partition_id: worth_relational::facade::identity::PartitionId::main(),
                    kind_id: worth_relational::facade::identity::KindId(1),
                    client_key: worth_relational::facade::symbols::ClientKey::raw(format!(
                        "large-{ordinal}"
                    )),
                    fields: crate::batches::field_patch("name", &name),
                }),
            ))
        },
    )
}

#[test]
fn a_commit_above_the_default_append_batch_commits_and_its_reopened_home_holds_its_bytes() {
    let request = crate::workload::serial_request();
    let execution = worth_execution::ExecutionRequest::serial(&request);
    let directory = tempfile::tempdir().unwrap();
    let location = directory.path().join("home");
    let home = open(&location, &execution).expect("a new home opens");
    crate::workload::commit(
        home.relational().runtime(),
        &execution,
        &main(),
        create_large(20),
    )
    .expect("a commit below the canonical limit lands");
    let published = crate::workload::artifacts_of(&execution, home.relational().runtime());
    let [large] = &published[..] else {
        panic!("one commit publishes one artifact: {}", published.len());
    };
    assert!(
        large.len() > DEFAULT_APPEND_BATCH_BYTES
            && (large.len() as u64) < CANONICAL_COMMIT_LIMIT_BYTES,
        "the artifact lies between the two limits: {}",
        large.len()
    );
    home.close(&execution);

    let home = open(&location, &execution).expect("the home reopens");
    assert!(
        crate::workload::artifacts_of(&execution, home.relational().runtime()) == published,
        "the reopened home holds the large artifact byte for byte"
    );
    create(&home, 1, &execution);
    home.close(&execution);
}

#[test]
fn a_commit_above_the_canonical_limit_is_refused_by_size_and_its_home_keeps_serving() {
    let request = crate::workload::serial_request();
    let execution = worth_execution::ExecutionRequest::serial(&request);
    let directory = tempfile::tempdir().unwrap();
    let location = directory.path().join("home");
    let home = open(&location, &execution).expect("a new home opens");
    create(&home, 1, &execution);
    let refused = crate::workload::commit(
        home.relational().runtime(),
        &execution,
        &main(),
        create_large(40),
    )
    .expect_err("a commit above the canonical limit does not land");
    let transactions::TransactionCommitError::PublicationDenied {
        denial:
            mvcc::RelationalPublicationDenial::DurablePublicationRefused(
                durability::RelationalDurablePublicationRefusal::ProvenNoEffect(failure),
            ),
        ..
    } = &refused
    else {
        panic!("the medium's refusal denies the commit: {refused:?}");
    };
    let durability::RelationalDurableMediumStop::EntryTooLarge {
        entry_bytes,
        maximum_bytes,
    } = failure.stop()
    else {
        panic!("the refusal names the commit's size: {failure:?}");
    };
    assert!(entry_bytes > 40 * FIELD_BYTES as u64);
    assert_eq!(maximum_bytes, CANONICAL_COMMIT_LIMIT_BYTES);
    let detail = refused.detail();
    assert!(
        detail.contains(&entry_bytes.to_string()) && detail.contains(&maximum_bytes.to_string()),
        "the refusal states both sizes: {detail}"
    );
    create(&home, 2, &execution);
    assert_published_nothing(home, &location, 2, &execution, "above the canonical limit");
}
