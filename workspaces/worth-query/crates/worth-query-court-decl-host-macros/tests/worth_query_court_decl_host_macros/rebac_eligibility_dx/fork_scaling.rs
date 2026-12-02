//! S18: forking a Directory environment writes the same beside ten times the
//! records, whether they reached the published root or still sit in the WAL
//! tail. What a fork allocates is measured on Memory, where the calling thread
//! does all of it, by `cost::environment_fork` (records and retired forks, at
//! most 1.1×); a Directory fork may run its scopes inline or on the execution
//! pool as load decides, so its thread's allocations are not a measure of its
//! work, and the files and bytes it adds to the Home are.
use std::path::Path;

use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_query_host::facade::forks::{AuthContext, ForkSpec};
use worth_query_host::facade::runtime::time::ControlledTime;

use super::roles::PublishDocument;
use super::*;

/// Files and bytes under a Directory Home.
fn stored(path: &Path) -> (usize, u64) {
    let mut total = (0, 0);
    for entry in std::fs::read_dir(path).expect("the Home's directory reads") {
        let entry = entry.expect("an entry");
        let meta = entry.metadata().expect("its metadata");
        if meta.is_dir() {
            let (files, bytes) = stored(&entry.path());
            total = (total.0 + files, total.1 + bytes);
        } else {
            total = (total.0 + 1, total.1 + meta.len());
        }
    }
    total
}

/// The files and bytes one fork adds to a Directory Home of `records`
/// published documents, checkpointed first when `checkpointed`.
fn fork_written(path: &Path, records: usize, checkpointed: bool) -> (i64, i64) {
    let clock = WorthQueryAdmissionClock::system();
    let time = Arc::new(ControlledTime::at_unix_secs(1_800_000_000));
    let home = program::open_at(Some(path), &clock, &time);
    let principal = program::principal(&home, &clock, "admin");
    let admin = home.session(&principal);
    for row in 0..records {
        let document = format!("scaling-{row:04}");
        let published = admin.run(PublishDocument {
            site: SITE.to_owned(),
            document,
        });
        published.expect("an unrelated document publishes");
    }
    if checkpointed {
        // The records reach the published root, so the fork reads no WAL tail.
        let serial = SerialRequest::from_memory(
            SerialMemoryBudget::new(Some(64 << 20)),
            CancellationSource::new().token(),
            None,
        );
        home.checkpoint(&ExecutionRequest::serial(&serial))
            .expect("a checkpoint");
    }
    let before = stored(path);
    let branches = admin.branches();
    let fork = branches
        .fork_environment(ForkSpec::sandbox("measured"))
        .expect("a fork");
    let after = stored(path);
    let auth = AuthContext::new(principal, &admin.fresh_scope());
    fork.discard(&auth)
        .map_err(|(_, denial)| denial)
        .expect("discarded");
    (
        after.0 as i64 - before.0 as i64,
        after.1 as i64 - before.1 as i64,
    )
}

#[test]
fn a_directory_fork_writes_the_same_beside_ten_times_the_records() {
    for checkpointed in [true, false] {
        let path = |label: &str| temp_home_path(&format!("{label}-{checkpointed}"));
        let (files, written) = fork_written(&path("fork-scale-small"), 10, checkpointed);
        let (large_files, large_written) =
            fork_written(&path("fork-scale-large"), 100, checkpointed);
        println!(
            "checkpointed {checkpointed}: 10 records +{files} files +{written} B / \
             100 records +{large_files} files +{large_written} B"
        );
        assert_eq!(files, large_files, "a fork adds no file per record");
        // Ten times the records would write ten times as much; a page boundary
        // is the only slack.
        assert!(
            large_written * 10 <= written * 11 + 4096,
            "nor bytes per record: {written} then {large_written}"
        );
    }
}
