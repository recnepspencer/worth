//! Where each merge stands after every history of reverts, folded through the
//! real `CustodyLedger` and, with `WORTH_SEMANTIC_GIT_TRACE_DIR`, written for
//! the Lean conformance executable (`proofs/lean/semantic_git`,
//! `MergeOccurrence`) to `merge_occurrence.ndjson`.
use std::fmt::Write as _;

use super::ledger::CustodyLedger;
use super::ledger_tests::record;
use super::occurrences::HomeMergeOccurrence as Occurrence;
use super::record::CustodyRecord;
use super::vocabulary::*;
use HomeCommitProvenanceKind as Kind;

pub(super) fn write_trace(name: &str, trace: &str) {
    if let Some(dir) = std::env::var_os("WORTH_SEMANTIC_GIT_TRACE_DIR") {
        std::fs::write(std::path::Path::new(&dir).join(name), trace).unwrap();
    }
}

fn kind_word(kind: Kind) -> &'static str {
    match kind {
        Kind::Merge => "merge",
        Kind::CherryPick => "cherry_pick",
        Kind::Revert => "revert",
        Kind::Promote => "promote",
        Kind::Reapply => "reapply",
    }
}

/// What a record names more precisely than history reads it.
fn refined(kind: Kind) -> Option<Kind> {
    match kind {
        Kind::Merge => Some(Kind::Promote),
        Kind::Revert => Some(Kind::Reapply),
        _ => None,
    }
}

const KINDS: [Kind; 5] = [
    Kind::Merge,
    Kind::CherryPick,
    Kind::Revert,
    Kind::Promote,
    Kind::Reapply,
];

/// Every history of up to four commits on one branch, each made by one kind
/// from an outside origin or an earlier commit, or an earlier commit named
/// again more precisely.
fn histories() -> Vec<Vec<HomeCommitProvenance>> {
    let mut all = vec![Vec::new()];
    let mut frontier = vec![Vec::<HomeCommitProvenance>::new()];
    for step in 0..4u64 {
        let mut next = Vec::new();
        for history in &frontier {
            let commit = 10 + step;
            let origins = std::iter::once(60).chain(history.iter().map(|made| made.commit));
            for origin in origins.collect::<Vec<_>>() {
                for kind in KINDS {
                    let mut extended = history.clone();
                    extended.push(HomeCommitProvenance {
                        branch: 1,
                        revision: commit,
                        commit,
                        kind,
                        origin,
                    });
                    next.push(extended);
                }
            }
            for earlier in history {
                if let Some(kind) = refined(earlier.kind) {
                    let mut extended = history.clone();
                    extended.push(HomeCommitProvenance { kind, ..*earlier });
                    next.push(extended);
                }
            }
        }
        all.extend(next.iter().cloned());
        frontier = next;
    }
    all
}

fn occurrence_word(occurrence: Occurrence) -> String {
    match occurrence {
        Occurrence::Active => "\"active\"".to_owned(),
        Occurrence::Undone { undo_commit } => format!("\"undone {undo_commit}\""),
        Occurrence::Reapplied { reapply_commit } => format!("\"reapplied {reapply_commit}\""),
    }
}

#[test]
fn merge_occurrences_follow_every_history_of_reverts() {
    let mut trace = String::new();
    let mut undone_seen = false;
    for history in histories() {
        let mut ledger = CustodyLedger::default();
        let mut made = Vec::new();
        for provenance in &history {
            record(&mut ledger, CustodyRecord::Provenance(*provenance))
                .expect("a fresh or refining record is consistent");
            made.push(format!(
                "[{},\"{}\",{}]",
                provenance.commit,
                kind_word(provenance.kind),
                provenance.origin
            ));
        }
        let occurrences: Vec<String> = (10..14)
            .filter_map(|merge| {
                let occurrence = ledger.occurrence(1, merge)?;
                Some(format!("[{merge},{}]", occurrence_word(occurrence)))
            })
            .collect();
        let undone: Vec<String> = ledger
            .undone_merges(1)
            .iter()
            .map(|(merge, undo_commit)| format!("[{},{undo_commit}]", merge.commit))
            .collect();
        undone_seen |= !undone.is_empty();
        writeln!(
            trace,
            r#"{{"made":[{}],"occurrence":[{}],"undone":[{}]}}"#,
            made.join(","),
            occurrences.join(","),
            undone.join(",")
        )
        .unwrap();
    }
    assert!(undone_seen);
    write_trace("merge_occurrence.ndjson", &trace);
}
