//! Release-scale probe: a Directory Home of many workspaces whose trigram and
//! BM25 postings far exceed the default 256 MiB maintenance allowance
//! checkpoints under it, cold-reopens from that checkpoint without a rebuild,
//! and serves a forked write after the reopen.
//!
//! Run: `cargo test --release -p worth-query-court-decl-host-single-source
//! --test worth_query_court_decl_host_single_source default_allowance --
//! --ignored --nocapture`, with `WORTH_SCALE_DOCUMENTS` (default 10000) and
//! `WORTH_SCALE_WORDS` (default 24) choosing the corpus.
use super::scopes::{assert_scopes, lease, oracle, postings_lower_bound, probe, rebuild_scopes, scoped};
use super::*;
use std::time::{Duration, Instant};

/// The Home's default maintenance memory allowance.
const ALLOWANCE_BYTES: u64 = 256 << 20;

fn setting(name: &str, default: u64) -> u64 {
    std::env::var(name).ok().and_then(|value| value.parse().ok()).unwrap_or(default)
}

fn timed<T>(step: impl FnOnce() -> T) -> (T, Duration) {
    let started = Instant::now();
    let result = step();
    (result, started.elapsed())
}

#[test]
#[ignore = "release-scale probe: run with --release --ignored --nocapture"]
fn default_allowance_checkpoints_postings_far_beyond_it_and_reopens_from_them() {
    let documents = setting("WORTH_SCALE_DOCUMENTS", 10_000);
    let words = setting("WORTH_SCALE_WORDS", 24) as usize;
    let workspaces = scoped(corpus(documents, words));
    let expected = oracle(&workspaces);
    let location = std::env::temp_dir().join(format!("worth-scale-postings-{}", std::process::id()));
    std::fs::create_dir(&location).unwrap();
    let directory = RankedSourceDirectory(location);
    let lease = lease(ALLOWANCE_BYTES);
    let execution = ExecutionRequest::leased(&lease);
    let emissions = Arc::new(AtomicUsize::new(0));
    let scope = request_scope();

    let (home, open) = timed(|| open_trigram_home(&directory.0, Some(workspaces.clone()), &emissions));
    let ((), build) = timed(|| {
        let session = home.session(authenticate_operator(home.runtime().installed_schema(), &scope));
        let request = session.request(&scope);
        rebuild_scopes(&request, &workspaces);
        assert_scopes(&request, &workspaces, &expected);
    });
    let (checkpoint, capture) = timed(|| home.checkpoint(&execution));
    let (closed, close) = timed(|| home.close(&execution));
    closed.unwrap().reclaim();

    // Reopen and read every scope before judging the checkpoint, so a refused
    // checkpoint still reports what its reopen costs: a replay and a rebuild.
    emissions.store(0, Ordering::Relaxed);
    let (reopened, reopen) = timed(|| open_trigram_home(&directory.0, None, &emissions));
    let before = reopened.storage().relational_cold_reads().unwrap();
    let authenticate = || authenticate_operator(reopened.runtime().installed_schema(), &scope);
    let reader = reopened.session(authenticate());
    let ((), first_read) = timed(|| assert_scopes(&reader.request(&scope), &workspaces, &expected));
    let read = reopened.storage().relational_cold_reads().unwrap().member_reads - before.member_reads;
    let rebuilt = emissions.load(Ordering::Relaxed);

    // A forked write after the cold reopen ranks its own edit.
    let side_name = BranchName::new("scale-side").unwrap();
    let branches = reader.branches();
    let revision = branches.observe(reader.branch()).unwrap().revision();
    let side = branches.create_branch(reader.branch(), &side_name, revision).unwrap().branch();
    let fork = reopened.session(authenticate()).on_branch(side);
    let (workspace, scope_rows) = &workspaces[0];
    let edited = scope_rows[0].0;
    fork.run_with_key(RenameTask { key: edited, title: "term term term term".into() }, &41).unwrap();
    assert_eq!(probe(&fork.request(&scope), workspace, "term"), [edited]);
    assert_eq!(probe(&reader.request(&scope), workspace, "term"), expected[0].0);
    eprintln!(
        "default allowance probe: {documents} documents x {words} words in {} scopes; open+seed \
         {open:?}, index build {build:?}, checkpoint {capture:?} ({}), close {close:?}, cold \
         reopen {reopen:?}, first grep+BM25 read of every scope {first_read:?} ({read} members, \
         {rebuilt} rows re-emitted, at least {} MiB of postings read)",
        workspaces.len(),
        match &checkpoint {
            Ok(summary) => format!("{} manifest bytes", summary.bytes),
            Err(refusal) => format!("refused: {refusal:?}"),
        },
        postings_lower_bound(read, workspaces.len()) >> 20,
    );
    drop((fork, branches));
    drop(reader);
    reopened.close(&execution).unwrap().reclaim();
    checkpoint.unwrap_or_else(|refusal| panic!("checkpoint refused: {refusal:?}"));
    assert_eq!(rebuilt, 0, "reopen readmits, never rebuilds");
}
