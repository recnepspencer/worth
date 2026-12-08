//! Release diagnostic for a public Directory Home with two maintained posting indexes.
#![forbid(unsafe_code)]
#![recursion_limit = "256"]
mod allocation;
mod directory;
mod measurement;
mod mutations;
mod program;
mod schema;
mod search;

use directory::ProfileDirectory;
use measurement::{stage, DirectorySize};
use mutations::{EditDocuments, IngestDocuments};
use program::{local_owner, open, DocumentProgram};
use schema::{DocumentSchema, DocumentView, COLLECTION};
use search::{FindTerm, FindTrigram};
use std::path::Path;
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock,
    branches::{BranchDenial, BranchName, MergeOutcome, PreviewOutcome},
    product::WorthQueryApplicationProductBranchCloseDenial,
    WorthQueryApplicationHomeCloseOutcome, WorthQueryApplicationHomeCloseReport,
    WorthQueryHomeCloseOptions, WorthQueryHostSession, DEFAULT_HOST_EXECUTION_POLICY,
};

type Session<'home> = WorthQueryHostSession<'home, DocumentSchema, DocumentProgram>;

fn main() {
    let count = environment("WORTH_PROFILE_DOCUMENTS", 1000);
    let edits = environment("WORTH_PROFILE_EDIT_WIDTH", 1);
    let cycles = environment("WORTH_PROFILE_CYCLES", 20);
    let commits = std::env::var("WORTH_PROFILE_DIRECT_COMMITS")
        .ok()
        .map(|value| value.parse().unwrap());
    let batch = environment("WORTH_PROFILE_INGEST_BATCH", count);
    allocation::start();
    println!("documents={count} ingest_batch={batch} edit_width={edits} cycles={cycles} direct_commits={commits:?}");
    exercise(
        count,
        batch,
        edits,
        commits.map_or(Edits::Branch(cycles), Edits::Direct),
    );
}

fn environment(name: &str, default: u64) -> u64 {
    std::env::var(name).map_or(default, |value| value.parse().unwrap())
}

#[derive(Clone, Copy)]
enum Edits {
    Branch(u64),
    Direct(u64),
}

fn exercise(count: u64, batch: u64, edits: u64, workload: Edits) {
    assert!((1..=count).contains(&edits) && batch > 0);
    let directory = ProfileDirectory::open_fresh();
    let path = directory.path();
    let clock = WorthQueryAdmissionClock::system();
    let close_checkpoint_only = std::env::var_os("WORTH_PROFILE_CLOSE_CHECKPOINT_ONLY").is_some();
    let home = stage("open empty", path, &clock, || {
        open(path, &clock, close_checkpoint_only)
    });
    let revision = {
        let session = home.local_session(local_owner(), &clock).unwrap();
        stage("ingest", path, &clock, || {
            for first in (1..=count).step_by(batch as usize) {
                session
                    .run(IngestDocuments {
                        collection: COLLECTION.into(),
                        first,
                        count: batch.min(count + 1 - first),
                    })
                    .unwrap();
            }
        });
        let _trigrams = stage("warm trigrams", path, &clock, || {
            let index = session.ensure_index_ready(trigram("sentinel")).unwrap();
            assert_eq!(
                session.query(trigram("sentinel")).unwrap()[0].body,
                mutations::body(1, 0)
            );
            index
        });
        let _terms = stage("warm terms", path, &clock, || {
            let index = session.ensure_index_ready(term("sentinel")).unwrap();
            assert_eq!(session.query(term("sentinel")).unwrap()[0].id, 1);
            index
        });
        let revision = match workload {
            Edits::Branch(cycles) => {
                measure_cycles(&session, path, &clock, edits, cycles);
                cycles
            }
            Edits::Direct(commits) => {
                stage("direct commits", path, &clock, || {
                    for revision in 1..=commits {
                        session
                            .run(EditDocuments {
                                collection: COLLECTION.into(),
                                first: 1,
                                count: edits,
                                revision,
                            })
                            .unwrap();
                    }
                });
                commits
            }
        };
        if std::env::var_os("WORTH_PROFILE_CENSUS").is_some() {
            println!(
                "Native owner census: {:?}",
                home.storage()
                    .inspect_retained_storage(&session.fresh_scope())
            );
        }
        let key = expected_probe(revision);
        assert_reads(
            revision,
            session.query(trigram(key)).unwrap(),
            session.query(term(key)).unwrap(),
        );
        revision
    };
    let uncovered_head = close_checkpoint_only.then(|| {
        let before = home
            .inspect_checkpoint(DEFAULT_HOST_EXECUTION_POLICY)
            .unwrap();
        assert!(before.journals[0].covered < before.journals[0].head);
        assert!(before.pending.is_none());
        before.journals[0].head
    });
    let (closed, covered) = stage("close", path, &clock, || {
        let closed = home
            .close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .unwrap();
        let WorthQueryApplicationHomeCloseReport::Directory(
            WorthQueryApplicationHomeCloseOutcome::Closed { checkpoint, .. },
        ) = closed.outcome()
        else {
            panic!("the Directory Home closes");
        };
        let selected = checkpoint
            .as_ref()
            .expect("default allowance selects the close checkpoint");
        let covered = selected.covered().0;
        assert!(covered > 1, "the close checkpoint covers the ingest");
        if let Some(head) = uncovered_head {
            assert_eq!(
                covered, head,
                "close captured the previously uncovered tail"
            );
        }
        println!("close checkpoint selected: {selected:?}");
        (closed, covered)
    });
    stage("reclaim", path, &clock, || closed.reclaim());
    let home = stage("reopen", path, &clock, || {
        open(path, &clock, close_checkpoint_only)
    });
    stage("read after reopen", path, &clock, || {
        let inspection = home
            .inspect_checkpoint(DEFAULT_HOST_EXECUTION_POLICY)
            .unwrap();
        assert_eq!(inspection.journals[0].covered, covered);
        let session = home.local_session(local_owner(), &clock).unwrap();
        let key = expected_probe(revision);
        assert_reads(
            revision,
            session.query_indexed(trigram(key)).unwrap(),
            session.query_indexed(term(key)).unwrap(),
        );
    });
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap()
        .reclaim();
}

fn measure_cycles(
    session: &Session<'_>,
    path: &Path,
    clock: &WorthQueryAdmissionClock,
    edits: u64,
    cycles: u64,
) {
    let before = DirectorySize::read(path);
    stage("fork, edit, merge and delete", path, clock, || {
        for revision in 1..=cycles {
            edit_from_branch(session, edits, revision, (revision == 1).then_some(path));
        }
    });
    let after = DirectorySize::read(path);
    println!(
        "growth over {cycles} cycles: {:?}",
        after.growth_since(&before)
    );
}

fn edit_from_branch(session: &Session<'_>, count: u64, revision: u64, capture_disk: Option<&Path>) {
    let mut disk = capture_disk.map(DirectorySize::read);
    let mut observe = |phase| {
        if let (Some(path), Some(before)) = (capture_disk, &mut disk) {
            let after = DirectorySize::read(path);
            let (live, peak) = allocation::sample();
            println!(
                "first {phase}: live={live} peak={peak} files={:?}",
                after.growth_since(before)
            );
            *before = after;
        }
    };
    let main = session.branch();
    let branches = session.branches();
    let name = BranchName::new(&format!("document-revision-{revision}")).unwrap();
    let side = branches
        .create_branch(main, &name, branches.observe(main).unwrap().revision())
        .unwrap()
        .branch();
    observe("fork");
    session
        .clone()
        .on_branch(side)
        .run(EditDocuments {
            collection: COLLECTION.into(),
            first: 1,
            count,
            revision,
        })
        .unwrap();
    observe("edit");
    let PreviewOutcome::Preview(preview) = branches.preview_merge(main, side).unwrap() else {
        panic!("each fork edits a document");
    };
    assert!(matches!(
        branches
            .merge(main, side, preview.review().unwrap())
            .unwrap(),
        MergeOutcome::Merged { .. }
    ));
    observe("merge");
    drop(preview);
    let retired = branches.delete_branch(&name);
    observe("delete");
    if let Err(denial) = retired {
        let pending = matches!(&denial, BranchDenial::Close(cause)
            if matches!(cause.as_ref(), WorthQueryApplicationProductBranchCloseDenial::OwnerCleanupPending(_)));
        assert!(
            pending && std::env::var_os("WORTH_PROFILE_ALLOW_PENDING_RETIREMENT").is_some(),
            "branch retirement failed: {denial:?}",
        );
        assert!(branches.branch(&name).unwrap().is_none());
        println!("owner cleanup pending after retiring revision {revision}: {denial:?}");
    }
}

fn expected_probe(revision: u64) -> &'static str {
    if revision == 0 {
        "sentinel"
    } else {
        "revised"
    }
}

fn assert_reads(revision: u64, trigram: Vec<DocumentView>, ranked: Vec<DocumentView>) {
    assert_eq!(trigram.len(), 1);
    assert_eq!(trigram, ranked);
    assert_eq!(trigram[0].id, 1);
    assert_eq!(trigram[0].body, mutations::body(1, revision));
}

fn trigram(key: &str) -> FindTrigram {
    FindTrigram {
        collection: COLLECTION.into(),
        key: key.into(),
    }
}

fn term(key: &str) -> FindTerm {
    FindTerm {
        collection: COLLECTION.into(),
        key: key.into(),
    }
}
