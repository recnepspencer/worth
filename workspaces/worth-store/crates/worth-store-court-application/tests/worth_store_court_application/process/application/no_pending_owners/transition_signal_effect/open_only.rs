//! An open with a recorded Signal plan can perform only that plan.
use super::*;

pub(super) fn refuse_changed_plan(
    fixture: WorldHomeFixture,
    request: &ExecutionRequest<'_, '_>,
    original: OriginalIdentity,
) {
    let result = execute(&fixture, request, original, Some(9));
    assert!(
        matches!(
            result,
            WorldDurablePublicationOutcome::RecoveryRequired {
                cause: WorldDurablePublicationDenial::PlannedSignalLeg(
                    WorldDurableMediumDenial::Frame(WorldDurableFrameDenial::DigestMismatch)
                ),
                ..
            }
        ),
        "{result:?}"
    );
}

pub(super) fn resume(
    fixture: &mut WorldHomeFixture,
    request: &ExecutionRequest<'_, '_>,
    original: OriginalIdentity,
) {
    match execute(fixture, request, original, None) {
        WorldDurablePublicationOutcome::Performed(publication) => {
            assert_eq!(publication.attempt_identity().ordinal(), original.attempt);
            assert_eq!(
                publication.new_product_head().selected_commit().ordinal(),
                original.commit
            );
            fixture
                .home
                .accept_home_program_transition_step(publication, request)
                .unwrap();
        }
        other => panic!("the recorded plan must execute on its original open: {other:?}"),
    }
}

fn execute(
    fixture: &WorldHomeFixture,
    request: &ExecutionRequest<'_, '_>,
    original: OriginalIdentity,
    replacement: Option<u64>,
) -> WorldDurablePublicationOutcome {
    let contracts = target_contracts(fixture, request);
    let world = fixture.home.world();
    let source = world
        .observation_port()
        .observe_root_product_branch()
        .unwrap();
    let resumption = fixture
        .home
        .resume_home_program_transition(
            &source,
            HomeProgramTransitionPlanDigest::from_recorded([7; 32]),
            1,
            contracts.target_meaning(request, 0).unwrap(),
            &[target_body_digest(request)],
            request,
        )
        .unwrap();
    let worth_store_application::ApplicationHomeProgramTransitionResumption::Recovered {
        step: 0,
        grant,
        claim,
    } = resumption
    else {
        panic!("the original target must have readmitted open custody");
    };
    assert_eq!(claim.attempt_identity().ordinal(), original.attempt);
    assert_eq!(claim.reserved_commit_identity().ordinal(), original.commit);
    assert!(
        claim.native_receipt().is_none(),
        "Native must have no effect"
    );
    let cancellation = RuntimeWorldCancellationSource::new();
    let port = world.publication_port();
    let opened = port
        .resume_home_transition_open(
            request,
            grant.plan(),
            HomeProgramTransitionStepAssociation::from_recorded(grant.plan().identity(), 0),
            grant.original(),
            grant.admission(),
            claim,
            CompositeComponentIntent::relational_and_signal(target_change()),
            &cancellation.token(),
            None,
        )
        .unwrap();
    let definition = match replacement {
        Some(version) => worth_runtime_bridge::facade::BridgePreparedAuthoredSignalLeg::Definition(
            fixture.prepare_authored_conditional_change(request, version),
        ),
        None => port
            .prepare_authored_signal_leg(request, &opened, None)
            .unwrap()
            .expect("the recovered original retains its acknowledged Signal plan"),
    };
    let prepared = target::prepare_target(fixture, request, &contracts, &source, &grant, opened);
    let mut outcome = port.execute_durable_authored_signal_leg(
        *request,
        prepared,
        definition,
        &cancellation.token(),
    );
    while let WorldDurablePublicationOutcome::Pending(pending) = outcome {
        request.consult().unwrap();
        outcome = pending.advance(request);
    }
    outcome
}
