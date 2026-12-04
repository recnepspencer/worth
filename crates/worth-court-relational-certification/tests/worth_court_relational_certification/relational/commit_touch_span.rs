//! What one branch's commits between two of its positions prove to a reader.
//!
//! With `WORTH_TOUCH_SPAN_TRACE=<path>` the history and each verdict are
//! written as NDJSON, which `lake exe conformance <path>` in
//! `proofs/lean/derived_reading` checks against the proved `verdict`.
use std::cell::RefCell;
use std::fmt::Write as _;

use super::durable_publication::branch_history_publications::{
    create_entity_outcome_on_branch, fork,
};
use worth_execution::ExecutionRequest;
use worth_relational::facade::{
    history::{BranchId, CommitId, RelationalDescriptiveTouch as Touch},
    publication::{
        CommitTouchRange, CommitTouchRangeOutcome, CommitTouchSpan,
        CommitTouchSpanVerdict as Verdict,
    },
    runtime::RelationalRuntime,
};
use worth_testkit_relational::{
    aspect_storage::publications::release_test_commit_snapshot,
    durable_publication::memory_runtime,
    shared_relational_certification_test_execution_policy::serial_request,
};

/// What was published, and what was judged of it.
#[derive(Default)]
struct Published {
    touches: Vec<Touch>,
    trace: String,
}

impl Published {
    /// The number the trace knows `touch` by.
    fn number(&mut self, touch: &Touch) -> usize {
        let known = self.touches.iter().position(|known| known == touch);
        known.unwrap_or_else(|| {
            self.touches.push(touch.clone());
            self.touches.len() - 1
        })
    }

    /// Creates one entity on `branch`, answering its commit and its touch.
    fn create(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        runtime: &RelationalRuntime,
        key: &str,
        branch: &BranchId,
    ) -> (CommitId, Touch) {
        let outcome = create_entity_outcome_on_branch(execution, runtime, key, branch.clone());
        release_test_commit_snapshot(runtime, &outcome);
        let envelope = outcome.envelope();
        let touches = envelope.descriptive_touches().exact_touches().unwrap();
        let numbers: Vec<_> = touches.iter().map(|touch| self.number(touch)).collect();
        let parents: Vec<_> = envelope.commit.parents.iter().map(|id| id.0).collect();
        let commit = outcome.commit.commit_id;
        writeln!(
            self.trace,
            r#"{{"kind":"commit","id":{},"parents":{parents:?},"touches":{numbers:?}}}"#,
            commit.0
        )
        .unwrap();
        let mut created = touches.iter();
        let created = created.find(|touch| matches!(touch, Touch::EntityLifecycle { .. }));
        (commit, created.unwrap().clone())
    }

    fn judged(&mut self, span: &CommitTouchSpan<'_>, depends_on: &Touch, verdict: Verdict) {
        let touch = self.number(depends_on);
        let (after, through, bound) = (span.after.0, span.through.0, span.maximum_commits);
        writeln!(
            self.trace,
            r#"{{"kind":"span","after":{after},"through":{through},"bound":{bound},"touch":{touch},"verdict":"{verdict:?}"}}"#,
        )
        .unwrap();
    }
}

#[test]
fn a_span_is_untouched_only_when_every_commit_of_its_own_branch_is_known_not_to_intersect() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let mut published = Published::default();
    let (main, sibling) = (BranchId("main".into()), BranchId("sibling-span".into()));
    let (base, _) = published.create(execution, &runtime, "base", &main);
    fork(execution, &runtime, &sibling.0);
    let (first, on_first) = published.create(execution, &runtime, "first", &main);
    let (aside, on_aside) = published.create(execution, &runtime, "aside", &sibling);
    let (second, on_second) = published.create(execution, &runtime, "second", &main);

    let published = RefCell::new(published);
    let feed = runtime.publication().commit_touches();
    let judge = |after, through, maximum_commits, depends_on: &Touch| {
        let span = CommitTouchSpan {
            requires_aggregate_touches: false,
            after,
            through,
            maximum_commits,
            intersects: &|touch| touch == depends_on,
        };
        let verdict = feed.span_verdict(execution, span).unwrap();
        let mut published = published.borrow_mut();
        published.judged(&span, depends_on, verdict);
        verdict
    };

    assert_eq!(judge(base, second, 2, &on_first), Verdict::Touched);
    assert_eq!(judge(base, second, 2, &on_second), Verdict::Touched);
    // The span excludes where it starts and includes where it ends.
    assert_eq!(judge(first, second, 2, &on_first), Verdict::Untouched);
    assert_eq!(judge(first, first, 0, &on_first), Verdict::Untouched);

    // The sibling's commit lies between them in the stream, not on the branch.
    assert_eq!(judge(base, second, 2, &on_aside), Verdict::Untouched);
    assert_eq!(judge(base, aside, 2, &on_aside), Verdict::Touched);
    assert_eq!(judge(base, aside, 2, &on_first), Verdict::Untouched);

    // A start this branch never had, or one beyond the bound, proves nothing.
    assert_eq!(judge(aside, second, 64, &on_aside), Verdict::Unretained);
    assert_eq!(judge(base, second, 1, &on_aside), Verdict::Unretained);
    // Neither does a commit that is not retained.
    let missing = CommitId(u64::MAX);
    assert_eq!(judge(base, missing, 64, &on_aside), Verdict::Unretained);

    if let Ok(path) = std::env::var("WORTH_TOUCH_SPAN_TRACE") {
        std::fs::write(path, &published.borrow().trace).unwrap();
    }
}

/// A range is read whole, newest commit first, or not at all.
#[test]
fn a_range_reads_each_commit_of_its_own_branch_once() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = memory_runtime();
    let mut published = Published::default();
    let (main, sibling) = (BranchId("main".into()), BranchId("sibling-range".into()));
    let (base, _) = published.create(execution, &runtime, "base", &main);
    fork(execution, &runtime, &sibling.0);
    let (first, on_first) = published.create(execution, &runtime, "first", &main);
    let (aside, _) = published.create(execution, &runtime, "aside", &sibling);
    let (second, on_second) = published.create(execution, &runtime, "second", &main);

    let feed = runtime.publication().commit_touches();
    let read = |after, through, maximum_commits| {
        let range = CommitTouchRange {
            after,
            through,
            maximum_commits,
        };
        let mut commits = Vec::new();
        let outcome = feed
            .read_span(execution, range, &mut |read| {
                assert!(!read.publishes_derived_output);
                commits.push((read.commit, read.touches.to_vec()));
            })
            .unwrap();
        (outcome, commits)
    };
    let (outcome, commits) = read(base, second, 2);
    assert_eq!(outcome, CommitTouchRangeOutcome::Whole);
    let [(newest, on_newest), (oldest, on_oldest)] = commits.as_slice() else {
        panic!("two commits: {commits:?}");
    };
    assert_eq!((*newest, *oldest), (second, first));
    assert!(on_newest.contains(&on_second) && on_oldest.contains(&on_first));
    assert_eq!(
        read(second, second, 0),
        (CommitTouchRangeOutcome::Whole, vec![])
    );
    for (after, through, bound) in [
        (base, second, 1),
        (aside, second, 64),
        (base, CommitId(u64::MAX), 64),
    ] {
        let (outcome, _) = read(after, through, bound);
        assert_eq!(outcome, CommitTouchRangeOutcome::Unretained);
    }
}
