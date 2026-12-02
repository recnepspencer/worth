//! A plain Relational open staged for its commit's WAL member and refused
//! before any owner effect: the refusal withdraws the open, nothing of the
//! attempt becomes durable, and no recovery custody outlives it.
use super::*;
use worth_relational::facade::mvcc::RelationalTransactionIntent;

fn prepare(
    f: &Fixture,
    request: &ExecutionRequest<'_, '_>,
    branch: &ProductBranchObservation,
    cancellation: &RuntimeWorldCancellationToken,
    name: &str,
) -> WorldPreparedPublicationWithoutSignal {
    let WorldOpenAttemptOutcome::Opened(opened) =
        f.world.publication_port().open_publication_without_signal(
            request,
            branch.clone(),
            f.recorder.program_source(branch),
            RelationalTransactionIntent::ordinary(),
            cancellation,
            None,
        )
    else {
        panic!("a plain Relational open");
    };
    let mut transaction = f
        .native
        .begin_branch_transaction(
            branch.basis().relational_basis(),
            RelationalTransactionIntent::ordinary(),
        )
        .unwrap();
    transaction
        .push_batch(
            worth_testkit_relational::durable_publication::batch_create(name),
            request.allocation_policy(),
        )
        .unwrap();
    let proposal = transaction.validate(request, &f.native).unwrap();
    opened.prepare_native(&f.native, request, proposal).unwrap()
}

#[test]
fn pre_effect_refusal_withdraws_a_staged_open_and_retains_no_custody() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut f = Fixture::journal(&request);
    let root = root(&mut f, &request);
    let rows = f.recorder.row_count();
    f.recorder.stage_submissions(true);
    let source = RuntimeWorldCancellationSource::new();
    let prepared = prepare(&f, &request, &root, &source.token(), "refused");
    assert_eq!(
        f.recorder.staged.lock().unwrap().len(),
        1,
        "the open is staged"
    );
    assert_eq!(f.recorder.row_count(), rows, "a staged open writes nothing");
    // Cancelled after the open is staged, so execution refuses before its
    // Relational leg while the open is still withdrawable.
    source.cancel();
    let outcome = f.world.publication_port().execute_durable_without_signal(
        request,
        prepared,
        &source.token(),
    );
    let WorldDurablePublicationOutcome::NoEffect(no_effect) = outcome else {
        panic!("a withdrawn staged open refuses with no effect: {outcome:?}");
    };
    assert_eq!(no_effect.cause(), NoEffectCause::CancelledBeforeEffect);
    assert!(f.recorder.staged.lock().unwrap().is_empty());
    assert_eq!(f.recorder.withdrawn.lock().unwrap().len(), 1);
    assert_eq!(
        f.recorder.row_count(),
        rows,
        "nothing of the attempt is durable"
    );
    let page = f
        .world
        .inspection_port()
        .recovery_page(None, std::num::NonZeroUsize::MIN)
        .unwrap();
    assert!(page.rows().is_empty(), "no recovery custody outlives it");
    drop(page);
    // The journal flights are free: the next plain mutation publishes.
    f.recorder.stage_submissions(false);
    let live = RuntimeWorldCancellationSource::new().token();
    let prepared = prepare(&f, &request, &root, &live, "published");
    let WorldDurablePublicationOutcome::Performed(performed) = f
        .world
        .publication_port()
        .execute_durable_without_signal(request, prepared, &live)
    else {
        panic!("the next plain mutation publishes");
    };
    drop((performed.consume(), no_effect, root));
    f.finish(&request);
}
