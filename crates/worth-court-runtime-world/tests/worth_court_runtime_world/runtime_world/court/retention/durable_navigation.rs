//! Workspace undo and redo on a journaled Home, across cold reopen.
//!
//! A step is journaled before Relational moves its branch head. Reopen
//! reinstalls the selected commit at exactly the step's generation, bound to
//! the Relational head the step installed, so World's reference and
//! Relational's branch head compare current together again.
use super::artifact_source::Fixture;
use std::num::NonZeroUsize;
use worth_execution::ExecutionRequest;
use worth_relational::facade::mvcc::RelationalTransactionIntent;
use worth_runtime_world::facade::*;

mod compaction;
mod crash_cuts;
mod protection;
mod relational_checkpoint;
mod signal_points;
mod world_checkpoint;

const BUDGET: NonZeroUsize = NonZeroUsize::new(64).unwrap();

fn root(f: &mut Fixture, request: &ExecutionRequest<'_, '_>) -> ProductBranchObservation {
    worth_testkit_relational::durable_publication::create_entity(request, &f.native, "seed");
    match f.offer(request, "workspace") {
        WorldDurableBootstrapOutcome::Performed(actual) => actual.product_branch().clone(),
        other => panic!("durable root: {other:?}"),
    }
}

fn head(f: &Fixture) -> ProductBranchObservation {
    f.world
        .observation_port()
        .observe_root_product_branch()
        .unwrap()
}

/// Publish one entity from `expected` and return the new head.
fn publish(
    f: &Fixture,
    request: &ExecutionRequest<'_, '_>,
    expected: ProductBranchObservation,
    entity: &str,
) -> ProductBranchObservation {
    let cancellation = RuntimeWorldCancellationSource::new();
    let port = f.world.publication_port();
    let opened = match port.open_publication_without_signal(
        request,
        expected.clone(),
        f.recorder.program_source(&expected),
        RelationalTransactionIntent::ordinary(),
        &cancellation.token(),
        None,
    ) {
        WorldOpenAttemptOutcome::Opened(value) => value,
        other => panic!("durable open: {other:?}"),
    };
    let mut transaction = f
        .native
        .begin_branch_transaction(
            expected.basis().relational_basis(),
            RelationalTransactionIntent::ordinary(),
        )
        .unwrap();
    transaction
        .push_batch(
            worth_testkit_relational::durable_publication::batch_create(entity),
            request.allocation_policy(),
        )
        .unwrap();
    let proposal = transaction.validate(request, &f.native).unwrap();
    let prepared = opened.prepare_native(&f.native, request, proposal).unwrap();
    match port.execute_durable_without_signal(*request, prepared, &cancellation.token()) {
        WorldDurablePublicationOutcome::Performed(done) => drop(done.consume()),
        other => panic!("durable publication: {other:?}"),
    }
    head(f)
}

/// The ordinals of a root and three commits published on it, oldest first.
/// Ordinals name commits across reopen, as undo records do.
fn three_commits(f: &mut Fixture, request: &ExecutionRequest<'_, '_>) -> Vec<u64> {
    let mut current = root(f, request);
    let mut commits = vec![current.selected_commit().ordinal()];
    for entity in ["first", "second", "third"] {
        current = publish(f, request, current, entity);
        commits.push(current.selected_commit().ordinal());
    }
    commits
}

/// Take one step from `head` to the commit with `ordinal` on its line.
fn step_to(
    f: &Fixture,
    request: &ExecutionRequest<'_, '_>,
    head: &ProductBranchObservation,
    ordinal: u64,
) -> Result<ProductBranchObservation, ProductBranchNavigationDenial> {
    let port = f.world.branch_port();
    let target = port
        .observe_recorded_step(request, head, ordinal, BUDGET)
        .unwrap();
    port.navigate_product_branch(request, head, &target)
}

/// The selected commit's ordinal and the reference generation.
fn at(observed: &ProductBranchObservation) -> (u64, u64) {
    (
        observed.selected_commit().ordinal(),
        observed.reference_generation().get(),
    )
}

fn parent(observed: &ProductBranchObservation) -> Option<u64> {
    observed
        .parent_commit()
        .map(CompositeCommitIdentity::ordinal)
}

/// World's head and Relational's branch head agree exactly.
fn owners_agree(f: &Fixture, observed: &ProductBranchObservation) {
    assert_eq!(&head(f), observed, "the reference serves this head");
    f.native
        .owner_component_services()
        .basis_port()
        .compare_current_exact(observed.basis().relational_basis())
        .expect("Relational's branch head is the reference's");
}

#[test]
fn undo_and_redo_reopen_at_the_generation_each_step_installed() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut f = Fixture::journal(&request);
    let commits = three_commits(&mut f, &request);
    let before = head(&f);
    let generation = before.reference_generation().get();

    let undone = step_to(&f, &request, &before, commits[2]).unwrap();
    assert_eq!(at(&undone), (commits[2], generation + 1));
    owners_agree(&f, &undone);
    drop((before, undone));

    let f = f.reopen(&request);
    let reopened = head(&f);
    assert_eq!(at(&reopened), (commits[2], generation + 1));
    owners_agree(&f, &reopened);

    // The undone commit is still retained, and redo returns to it.
    let redone = step_to(&f, &request, &reopened, commits[3]).unwrap();
    assert_eq!(at(&redone), (commits[3], generation + 2));
    drop((reopened, redone));
    let f = f.reopen(&request);
    let reopened = head(&f);
    assert_eq!(at(&reopened), (commits[3], generation + 2));
    owners_agree(&f, &reopened);
    drop(reopened);
    f.finish(&request);
}

#[test]
fn a_multi_commit_step_and_a_write_from_its_head_reopen_on_the_same_line() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut f = Fixture::journal(&request);
    let commits = three_commits(&mut f, &request);

    // One step back over two commits, as a modal group's undo does.
    let undone = step_to(&f, &request, &head(&f), commits[1]).unwrap();
    assert_eq!(at(&undone).0, commits[1]);
    drop(undone);
    let f = f.reopen(&request);
    let reopened = head(&f);
    assert_eq!(at(&reopened).0, commits[1]);
    owners_agree(&f, &reopened);

    // And forward over both again, after reopen.
    let redone = step_to(&f, &request, &reopened, commits[3]).unwrap();
    assert_eq!(at(&redone).0, commits[3]);
    let rewound = step_to(&f, &request, &redone, commits[1]).unwrap();
    drop((reopened, redone));

    // A write from the rewound head descends from it, at the next generation.
    let written = publish(&f, &request, rewound.clone(), "diverged");
    assert_eq!(parent(&written), Some(commits[1]));
    assert_eq!(at(&written).1, at(&rewound).1 + 1);
    let expected = at(&written);
    drop((rewound, written));
    let f = f.reopen(&request);
    let reopened = head(&f);
    assert_eq!(at(&reopened), expected);
    assert_eq!(parent(&reopened), Some(commits[1]));
    owners_agree(&f, &reopened);

    // And the Home keeps writing from it.
    let next = publish(&f, &request, reopened, "after-reopen");
    assert_eq!(at(&next).1, expected.1 + 1);
    owners_agree(&f, &next);
    drop(next);
    f.finish(&request);
}

#[test]
fn a_stale_or_off_line_step_refuses_without_a_journal_record() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut f = Fixture::journal(&request);
    let commits = three_commits(&mut f, &request);
    let current = head(&f);
    let port = f.world.branch_port();
    let target = port
        .observe_recorded_step(&request, &current, commits[2], BUDGET)
        .unwrap();
    // The head moves after the step was observed.
    let moved = publish(&f, &request, current.clone(), "moved");
    let rows = f.recorder.row_count();
    assert!(matches!(
        port.navigate_product_branch(&request, &current, &target),
        Err(ProductBranchNavigationDenial::HeadMoved)
    ));
    assert!(matches!(
        port.navigate_product_branch(&request, &moved, &target),
        Err(ProductBranchNavigationDenial::NotOnFirstParentLine)
    ));
    assert_eq!(f.recorder.row_count(), rows, "no step was journaled");
    owners_agree(&f, &moved);
    drop((current, target, moved));
    let f = f.reopen(&request);
    assert_eq!(f.recorder.row_count(), rows);
    owners_agree(&f, &head(&f));
    f.finish(&request);
}
