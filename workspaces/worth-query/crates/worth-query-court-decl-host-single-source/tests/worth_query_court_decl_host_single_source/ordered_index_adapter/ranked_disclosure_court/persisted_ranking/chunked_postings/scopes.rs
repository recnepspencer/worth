//! Many workspace scopes whose postings together far exceed a checkpoint's
//! memory allowance: the checkpoint holds one scope's index image and one
//! chunk at a time, so it fits an allowance smaller than the postings.
use super::*;
use crate::ordered_index_adapter::ranked_titles::FindRankedTitles;
use std::num::NonZeroUsize;
use worth_execution::{CancellationToken, ExecutionResourceLease, LeaseRequest};

/// Documents per workspace scope; a scope's Source admits 128 rows.
const SCOPE_DOCUMENTS: usize = 100;
const CHUNK_BYTES: u64 = 1 << 20;

/// `rows` split into scopes; the first is `main`, which the court's rename
/// operation edits.
pub(super) fn scoped(rows: Vec<(u64, String)>) -> Workspaces {
    rows.chunks(SCOPE_DOCUMENTS)
        .enumerate()
        .map(|(index, scope)| match index {
            0 => ("main".to_owned(), scope.to_vec()),
            _ => (format!("ws-{index}"), scope.to_vec()),
        })
        .collect()
}

pub(super) fn lease(memory_bytes: u64) -> ExecutionResourceLease<'static> {
    ExecutionResourceLease::serial(LeaseRequest {
        policy: ExecutionRequestPolicy::new(
            ExecutionPosture::Serial,
            DeterminismContract::CanonicalBitwise,
            ExecutionBudget::new(NonZeroUsize::MIN, Some(memory_bytes), None),
        ),
        cancellation: CancellationToken::new(),
        deadline: None,
    })
    .unwrap()
}

fn find(workspace: &str, term: &str) -> FindRankedTitles {
    FindRankedTitles {
        workspace: workspace.into(),
        term: term.into(),
    }
}

pub(super) fn probe(request: &Request<'_, '_, '_>, workspace: &str, term: &str) -> Vec<u64> {
    keys(request.query(find(workspace, term)).execute().unwrap().rows())
}

pub(super) fn rebuild_scopes(request: &Request<'_, '_, '_>, workspaces: &Workspaces) {
    for (workspace, _) in workspaces {
        let index = request.query(find(workspace, "term")).open_index::<RankedTitles>().unwrap();
        request.query(find(workspace, "term")).rebuild_index(&index).unwrap();
    }
}

/// Each scope's expected BM25 winner and grep hits, from the corpus alone.
pub(super) fn oracle(workspaces: &Workspaces) -> Vec<(Vec<u64>, Vec<u64>)> {
    workspaces
        .iter()
        .map(|(_, rows)| (authorized_winner(&borrowed(rows)), marker_keys(rows)))
        .collect()
}

pub(super) fn assert_scopes(
    request: &Request<'_, '_, '_>,
    workspaces: &Workspaces,
    expected: &[(Vec<u64>, Vec<u64>)],
) {
    for ((workspace, _), (ranked, markers)) in workspaces.iter().zip(expected) {
        assert_eq!(&probe(request, workspace, "term"), ranked, "{workspace} BM25");
        assert_eq!(&probe(request, workspace, MARKER_PROBE), markers, "{workspace} grep");
    }
}

/// The postings bytes a reopen read back, at least: every chunk but each
/// scope's last is full. One further member read is the index catalog.
pub(super) fn postings_lower_bound(member_reads: u64, scopes: usize) -> u64 {
    member_reads.saturating_sub(1 + scopes as u64) * CHUNK_BYTES
}

#[test]
fn postings_beyond_the_checkpoint_allowance_checkpoint_and_reopen_from_their_chunks() {
    let allowance = 64 << 20;
    let workspaces = scoped(corpus(2_000, 24));
    let expected = oracle(&workspaces);
    let location = std::env::temp_dir().join(format!("worth-tight-postings-{}", std::process::id()));
    std::fs::create_dir(&location).unwrap();
    let directory = RankedSourceDirectory(location);
    let lease = lease(allowance);
    let execution = ExecutionRequest::leased(&lease);
    let emissions = Arc::new(AtomicUsize::new(0));
    let scope = request_scope();

    let home = open_trigram_home(&directory.0, Some(workspaces.clone()), &emissions);
    {
        let session = home.session(authenticate_operator(home.runtime().installed_schema(), &scope));
        let request = session.request(&scope);
        rebuild_scopes(&request, &workspaces);
        assert_scopes(&request, &workspaces, &expected);
    }
    // A single postings frame (the superseded format) would need all of its
    // bytes funded at once: more than this allowance holds.
    home.checkpoint(&execution).unwrap_or_else(|refused| panic!("checkpoint refused: {refused:?}"));
    home.close(&execution).unwrap().reclaim();

    emissions.store(0, Ordering::Relaxed);
    let reopened = open_trigram_home(&directory.0, None, &emissions);
    let before = reopened.storage().relational_cold_reads().unwrap();
    {
        let session =
            reopened.session(authenticate_operator(reopened.runtime().installed_schema(), &scope));
        assert_scopes(&session.request(&scope), &workspaces, &expected);
    }
    let read = reopened.storage().relational_cold_reads().unwrap().member_reads - before.member_reads;
    let postings = postings_lower_bound(read, workspaces.len());
    assert!(postings > allowance + allowance / 2, "{postings} postings bytes against a {allowance} allowance");
    assert_eq!(emissions.load(Ordering::Relaxed), 0, "reopen readmits, never rebuilds");
    reopened.close(&execution).unwrap().reclaim();
}
