use std::sync::Barrier;

use worth_execution::ExecutionRequest;
use worth_query_host::facade::{
    runtime::WorthQueryApplicationQueryResourceProfile, WorthQueryHostSession,
    WorthQuerySessionRunDenial,
};
use worth_query_testkit_document_retention::facade::document_retention_model::operator_identity::{
    authenticate_operator, request_scope,
};

use super::{
    home_lease, keys, limits, open_directory_home_with_limits, AssetSpec, CreateAsset,
    FindByTitlePrefix, Home, Program, ShopFloorSchema,
};
use crate::directory::TestDirectory;

const WRITERS: usize = 4;
const READERS: usize = 8;
const ROUNDS: usize = 8;

#[test]
fn concurrent_automatic_mutations_each_commit_on_one_directory_branch() {
    let directory = TestDirectory::new("concurrent-automatic-mutations");
    let home = &open(&directory);
    let start = &Barrier::new(WRITERS);
    let commits = std::thread::scope(|threads| {
        let writers: Vec<_> = (1..=WRITERS)
            .map(|id| {
                threads.spawn(move || {
                    let session = session(home);
                    start.wait();
                    session.run(asset(id as u64))
                })
            })
            .collect();
        writers
            .into_iter()
            .map(|writer| writer.join().unwrap())
            .collect::<Vec<_>>()
    });
    for commit in commits {
        commit.expect("each automatic mutation commits");
    }
    let actual = read_keys(home);
    assert_eq!(actual, (1..=WRITERS as u64).collect::<Vec<_>>());

    let session = session(home);
    let key = 17;
    let id = WRITERS as u64 + 1;
    session
        .run_with_key(asset(id), &key)
        .expect("explicit commit");
    assert!(matches!(
        session.run_with_key(asset(id), &key),
        Err(WorthQuerySessionRunDenial::AlreadyCommitted(_)
            | WorthQuerySessionRunDenial::RecoveredCommitted(_))
    ));
    assert_eq!(read_keys(home), (1..=id).collect::<Vec<_>>());
}

#[test]
fn concurrent_branch_head_index_reads_observe_complete_commits() {
    let directory = TestDirectory::new("concurrent-branch-head-index-reads");
    let home = &open(&directory);
    let initial_version = session(home)
        .query_result(title_query())
        .expect("initial index read")
        .receipt()
        .inspect()
        .basis()
        .version();
    let start = &Barrier::new(READERS + WRITERS);
    let (reads, commits) = std::thread::scope(|threads| {
        let writers: Vec<_> = (0..WRITERS)
            .map(|writer| {
                threads.spawn(move || {
                    let session = session(home);
                    let mut commits = Vec::new();
                    for round in 0..ROUNDS {
                        let id = (writer * ROUNDS + round + 1) as u64;
                        start.wait();
                        commits.push(session.run(asset(id)).map(|commit| {
                            (commit.receipt().commit_reference().version_id.as_u64(), id)
                        }));
                    }
                    commits
                })
            })
            .collect();
        let readers: Vec<_> = (0..READERS)
            .map(|_| {
                threads.spawn(|| {
                    let session = session(home);
                    let mut reads = Vec::new();
                    for _ in 0..ROUNDS {
                        start.wait();
                        for _ in 0..4 {
                            reads.push(session.query_result(title_query()).map(|result| {
                                let version = result.receipt().inspect().basis().version();
                                (version, keys(result.rows()))
                            }));
                        }
                    }
                    reads
                })
            })
            .collect();
        let reads = readers
            .into_iter()
            .map(|reader| {
                reader
                    .join()
                    .unwrap()
                    .into_iter()
                    .map(|read| read.expect("branch-head managed-index read"))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let commits = writers
            .into_iter()
            .flat_map(|writer| writer.join().unwrap())
            .map(|commit| commit.expect("writer commits while the index serves readers"))
            .collect::<Vec<_>>();
        (reads, commits)
    });
    assert_consistent_snapshots(&reads, &commits, initial_version);
    let actual = read_keys(home);
    assert_eq!(actual, (1..=(WRITERS * ROUNDS) as u64).collect::<Vec<_>>());
}

fn assert_consistent_snapshots(
    reads: &[Vec<(u64, Vec<u64>)>],
    commits: &[(u64, u64)],
    initial_version: u64,
) {
    for reader in reads {
        let mut previous = initial_version;
        for (version, keys) in reader {
            assert!(*version >= previous);
            assert!(
                *version == initial_version || commits.iter().any(|(commit, _)| commit == version)
            );
            let mut expected: Vec<_> = commits
                .iter()
                .filter(|(commit, _)| commit <= version)
                .map(|&(_, id)| id)
                .collect();
            expected.sort_unstable();
            let mut actual = keys.clone();
            actual.sort_unstable();
            assert_eq!(actual, expected, "rows at branch version {version}");
            previous = *version;
        }
    }
}

fn open(directory: &TestDirectory) -> Home {
    let lease = home_lease();
    let home = open_directory_home_with_limits(
        directory.path(),
        &ExecutionRequest::leased(&lease),
        true,
        &[],
        limits(None, None).with_query_profile(WorthQueryApplicationQueryResourceProfile::default()),
    );
    session(&home)
        .ensure_index_ready(title_query())
        .expect("index is ready before concurrency");
    home
}

fn session(home: &Home) -> WorthQueryHostSession<'_, ShopFloorSchema, Program> {
    let principal = authenticate_operator(home.runtime().installed_schema(), &request_scope());
    home.session(principal)
}

fn asset(key: u64) -> CreateAsset {
    CreateAsset {
        floor: "floor-1".into(),
        spec: AssetSpec::i64_only(key, "Concurrent", (0, 1), [0, 0, 0], [1, 1, 1]),
    }
}

fn title_query() -> FindByTitlePrefix {
    FindByTitlePrefix {
        floor: "floor-1".into(),
        prefix: "Concurrent".into(),
    }
}

fn read_keys(home: &Home) -> Vec<u64> {
    let mut actual = keys(
        &session(home)
            .query(title_query())
            .expect("final index read"),
    );
    actual.sort_unstable();
    actual
}
