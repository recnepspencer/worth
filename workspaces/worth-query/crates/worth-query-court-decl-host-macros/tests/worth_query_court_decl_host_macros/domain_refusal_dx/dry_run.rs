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
        .dry_run(ReceiveLot { lot: 1, quantity })
        .unwrap_err();
    let WorthQuerySessionRunDenial::Uncommitted(WorthQueryApplicationUncommitted::Denied(commit)) =
        &denial
    else {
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
    fn collect(path: &Path, files: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in std::fs::read_dir(path).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                collect(&path, files);
            } else if kind.is_file() {
                files.insert(path.clone(), std::fs::read(path).unwrap());
            }
        }
    }
    let mut files = BTreeMap::new();
    collect(home, &mut files);
    files
}
