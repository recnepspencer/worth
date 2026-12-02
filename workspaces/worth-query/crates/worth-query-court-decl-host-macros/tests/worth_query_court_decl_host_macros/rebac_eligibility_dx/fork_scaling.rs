//! S18: forking an environment costs the same beside ten times the records, on
//! each medium: what a Memory fork allocates, and the files and bytes a Directory
//! fork adds to its Home.
use std::path::Path;

use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_query_host::facade::forks::{AuthContext, ForkSpec};
use worth_query_host::facade::runtime::time::ControlledTime;

use super::roles::PublishDocument;
use super::*;
use crate::cost::measure;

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

/// What one fork allocates, and on Directory the files and bytes it adds, in a
/// Home of `records` published documents.
fn fork_cost(path: Option<PathBuf>, records: usize) -> ((usize, usize), Option<(i64, i64)>) {
    let clock = WorthQueryAdmissionClock::system();
    let time = Arc::new(ControlledTime::at_unix_secs(1_800_000_000));
    let home = program::open_at(path.as_deref(), &clock, &time);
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
    if home.is_directory() {
        // The records reach the published root, so the fork reads no WAL tail.
        let serial = SerialRequest::from_memory(
            SerialMemoryBudget::new(Some(64 << 20)),
            CancellationSource::new().token(),
            None,
        );
        home.checkpoint(&ExecutionRequest::serial(&serial))
            .expect("a checkpoint");
    }
    let before = path.as_deref().map(stored);
    let branches = admin.branches();
    let mut fork = None;
    let allocated =
        measure(|| fork = Some(branches.fork_environment(ForkSpec::sandbox("measured"))));
    let fork = fork.expect("measured").expect("a fork");
    let written = path
        .as_deref()
        .map(stored)
        .zip(before)
        .map(|(after, before)| {
            (
                after.0 as i64 - before.0 as i64,
                after.1 as i64 - before.1 as i64,
            )
        });
    let auth = AuthContext::new(principal, &admin.fresh_scope());
    fork.discard(&auth)
        .map_err(|(_, denial)| denial)
        .expect("discarded");
    (allocated, written)
}

#[test]
fn a_fork_allocates_and_writes_the_same_beside_ten_times_the_records() {
    for directory in [false, true] {
        let path = |label: &str| directory.then(|| temp_home_path(label));
        let small = fork_cost(path("fork-scale-small"), 10);
        let large = fork_cost(path("fork-scale-large"), 100);
        println!("directory {directory}: 10 records {small:?} / 100 records {large:?}");
        match (small.1, large.1) {
            // A scan of ten times the records would allocate ten times as much.
            (None, None) => assert_eq!(small.0, large.0, "a Memory fork allocates alike"),
            // A Directory fork's allocations follow its background I/O, so what it
            // stores is the measure there.
            (Some((files, written)), Some((large_files, large_written))) => {
                assert_eq!(files, large_files, "a fork adds no file per record");
                let grown = large_written * 4 <= written * 5 + 4096;
                assert!(
                    grown,
                    "nor bytes per record: {written} then {large_written}"
                );
            }
            other => panic!("one medium: {other:?}"),
        }
    }
}
