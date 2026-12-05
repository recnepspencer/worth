//! The installed mutation and commit-boundary invariant run on both Home media.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;
use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationCommitDenialKind, WorthQueryApplicationUncommitted,
};
use worth_query_host::facade::{WorthQueryHomeCloseOptions, WorthQuerySessionRunDenial};

use super::invariant::{capacity_message, BIN_CAPACITY, BIN_CAPACITY_EXCEEDED};
use super::program::{open, open_memory, principal, StockHome};
use super::schema::ReceiveLot;
use super::{assert_refusal, lot, temp_home_path};

#[test]
fn dry_run_runs_the_installed_invariant_without_opening_a_publication() {
    let clock = WorthQueryAdmissionClock::system();
    let path = temp_home_path("dry-run");
    let memory = open_memory(&clock);
    assert_dry_runs(&memory, &clock, None);
    commit_same_intent(&memory, &clock);
    memory
        .close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap()
        .reclaim();

    let directory = open(&path, &clock);
    assert_dry_runs(&directory, &clock, Some(&path));
    commit_same_intent(&directory, &clock);
    directory
        .close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap()
        .reclaim();
}

fn assert_dry_runs(home: &StockHome, clock: &WorthQueryAdmissionClock, path: Option<&Path>) {
    let session = home.session(principal(home, clock, "owner"));
    let basis = home.committed_basis_version();
    let before = path.map(persisted_files);
    let quantity = BIN_CAPACITY + 50;
    let denial = session
        .compute()
        .dry_run(ReceiveLot { lot: 1, quantity })
        .unwrap_err();
    let WorthQuerySessionRunDenial::Uncommitted(uncommitted) = &denial else {
        panic!("expected the installed invariant to refuse the candidate: {denial:?}");
    };
    let WorthQueryApplicationUncommitted::Denied(commit) = uncommitted.as_ref() else {
        panic!("expected the installed invariant to refuse the candidate: {denial:?}");
    };
    assert_eq!(
        commit.kind(),
        WorthQueryApplicationCommitDenialKind::CustomInvariantDenied
    );
    assert_refusal(
        denial.domain_refusal(),
        BIN_CAPACITY_EXCEEDED,
        &capacity_message(1, quantity),
    );

    for _ in 0..2 {
        session
            .compute()
            .dry_run(ReceiveLot {
                lot: 1,
                quantity: BIN_CAPACITY,
            })
            .unwrap();
        assert!(!home.committed_basis_version().changed_since(basis));
    }
    if let Some((path, before)) = path.zip(before) {
        let after = persisted_files(path);
        let changed: Vec<_> = after
            .iter()
            .filter(|(name, bytes)| before.get(*name) != Some(*bytes))
            .map(|(name, _)| name.strip_prefix(path).unwrap())
            .collect();
        assert!(
            changed.is_empty(),
            "dry-run wrote durable files: {changed:?}"
        );
        assert_eq!(after.len(), before.len(), "dry-run removed a durable file");
    }
    assert_eq!(lot(home, clock, 1).quantity, 40);
}

fn commit_same_intent(home: &StockHome, clock: &WorthQueryAdmissionClock) {
    let session = home.session(principal(home, clock, "owner"));
    session
        .run(ReceiveLot {
            lot: 1,
            quantity: BIN_CAPACITY,
        })
        .unwrap();
    assert_eq!(lot(home, clock, 1).quantity, BIN_CAPACITY);
}

fn persisted_files(home: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn collect(path: &Path, mutation_lock: &Path, files: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in std::fs::read_dir(path).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                collect(&path, mutation_lock, files);
            } else if kind.is_file() && path != mutation_lock {
                files.insert(path.clone(), std::fs::read(path).unwrap());
            }
        }
    }
    let mut files = BTreeMap::new();
    // This file coordinates mutation ownership and Windows locks its bytes
    // while the Home is open. Snapshot all publication data around the dry runs.
    let mutation_lock = home.join("namespace").join("mutation.lock");
    collect(home, &mutation_lock, &mut files);
    files
}

#[test]
fn program_typed_home_refuses_an_unchecked_invariant_under_parallel_placement() {
    use super::{program, schema::ReadLot};
    use crate::execution_authority::process_execution_authority;
    use std::num::NonZeroUsize;
    use worth_query_host::facade::ExecutionPlacement;

    let clock = WorthQueryAdmissionClock::system();
    let workers = NonZeroUsize::new(2).unwrap();
    let placement = ExecutionPlacement::Parallel {
        max_workers: workers,
    };
    let home = worth_query_host::Home::<program::StockProgram>::open_memory(
        program::config(&clock)
            .with_execution_authority(process_execution_authority())
            .with_execution_placement(placement),
    )
    .unwrap();
    let session = home
        .local_session(program::local_principal("owner"), &clock)
        .unwrap()
        .with_placement(placement);
    let intent = ReceiveLot {
        lot: 1,
        quantity: BIN_CAPACITY,
    };
    let denied = session.compute().dry_run(intent.clone()).unwrap_err();
    assert!(matches!(
        &denied,
        WorthQuerySessionRunDenial::Uncommitted(uncommitted) if matches!(uncommitted.as_ref(), WorthQueryApplicationUncommitted::Denied(cause) if matches!(cause.kind(), WorthQueryApplicationCommitDenialKind::ExecutionUncheckedCustomKernel { .. }))
    ));
    assert_eq!(session.query(ReadLot { lot: 1 }).unwrap()[0].quantity, 40);
    let serial = session.with_placement(ExecutionPlacement::Serial);
    serial.compute().dry_run(intent.clone()).unwrap();
    serial.run(intent).unwrap();
    assert_eq!(
        serial.query(ReadLot { lot: 1 }).unwrap()[0].quantity,
        BIN_CAPACITY
    );
    home.retire(placement.apply_to(worth_query_host::facade::DEFAULT_HOST_EXECUTION_POLICY))
        .unwrap_or_else(|refused| panic!("retiring the program-typed Home refused: {refused:?}"));
}
