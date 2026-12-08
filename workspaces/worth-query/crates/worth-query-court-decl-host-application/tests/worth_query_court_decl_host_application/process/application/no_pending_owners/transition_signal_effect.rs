//! Cold recovery of the same positioned transition with a recorded Signal leg.
use super::{
    close, transition_open_original as original, transition_opening,
    transition_source::interrupted::{proposed, target_registry},
};
use std::num::NonZeroUsize;
use std::time::Duration;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{
    HomeProgramTransitionPlanDigest, HomeProgramTransitionStepAssociation,
};
use worth_query_testkit_application_oracle::world_home::{
    open_with_authored_conditional, WorldHomeFixture,
};
use worth_relational::facade::{
    mvcc::RelationalTransactionIntent,
    runtime::{home_program_transition_body_digest, PreparedRelationalHomeProgramContracts},
};
use worth_runtime_bridge::facade::{
    BridgeDurableDefinitionPublicationDenial, BridgePreparedAuthoredSignalLeg,
};
use worth_runtime_world::facade::*;

mod open_only;
mod programme;
mod target;
mod trace;
use target::{interrupt_target, OriginalIdentity};

#[derive(Clone, Copy)]
enum InterruptedAfter {
    SignalPlan,
    Native,
    Signal,
}

#[test]
fn transition_with_a_recorded_signal_plan_resumes_without_reissuing_the_original() {
    recover_from_cut(InterruptedAfter::SignalPlan);
}

#[test]
fn interrupted_transition_continues_the_recorded_signal_leg_once() {
    recover_from_cut(InterruptedAfter::Native);
}

#[test]
fn interrupted_transition_selects_an_already_durable_signal_effect_once() {
    recover_from_cut(InterruptedAfter::Signal);
}

fn recover_from_cut(cut: InterruptedAfter) {
    let directory = tempfile::tempdir().unwrap();
    let policy = crate::workload::serial_request();
    let request = ExecutionRequest::serial(&policy);
    let fixture = open_with_authored_conditional(
        worth_query_testkit_application_oracle::home_opening::request(
            directory.path(),
            crate::workload::runtime_builder(crate::schema_transition::SOURCE),
        ),
        &request,
    )
    .unwrap();
    let root = fixture.bootstrap_root(&request);
    let before = root.product_branch();
    let predecessor = trace::Predecessor::observe(&fixture, before);
    let expected = fixture.evaluate_authored_conditional(&request, before);
    assert_eq!(expected, 2);
    let (overlay, predecessor_key) = fixture.authored_conditional_overlay(before);
    overlay
        .persist(
            0,
            predecessor_key.disclosure_scope_key,
            &request,
            &[(predecessor_key, &expected.to_be_bytes())],
        )
        .unwrap();
    drop(root);
    let generation = predecessor.signal_generation;
    close(fixture.home, &request);

    let open = || {
        open_with_authored_conditional(
            transition_opening::successor_request(directory.path()),
            &request,
        )
        .unwrap()
    };
    let mut fixture = open();
    let definition = fixture.prepare_authored_conditional_change(&request, 7);
    let identity = interrupt_target(
        &mut fixture,
        &request,
        cut,
        worth_runtime_bridge::facade::BridgePreparedAuthoredSignalLeg::Definition(definition),
    );
    let interrupted_incarnation = fixture.home.incarnation();
    let selected = fixture
        .home
        .world()
        .observation_port()
        .observe_root_product_branch()
        .unwrap();
    assert_eq!(selected.reference_generation().get(), 0);
    drop((selected, fixture));

    let fixture = open();
    assert_ne!(fixture.home.incarnation(), interrupted_incarnation);
    let claim = recovered_original(&fixture);
    assert_eq!(claim.attempt_identity().ordinal(), identity.attempt);
    assert_eq!(claim.reserved_commit_identity().ordinal(), identity.commit);
    let cold = predecessor.cold_cut(&fixture, &claim);
    assert_eq!(
        fixture.authored_signal_generation(),
        generation + u64::from(matches!(cut, InterruptedAfter::Signal)),
    );
    let fixture = if matches!(cut, InterruptedAfter::SignalPlan) {
        drop(claim);
        open_only::refuse_changed_plan(fixture, &request, identity);
        let mut fixture = open();
        assert_eq!(fixture.authored_signal_generation(), generation);
        open_only::resume(&mut fixture, &request, identity);
        fixture
    } else {
        assert_eq!(
            continue_original(&fixture, &request, claim, None, None),
            identity.commit
        );
        fixture
    };
    assert_eq!(fixture.authored_signal_generation(), generation + 1);
    close(fixture.home, &request);

    let fixture = open();
    assert_eq!(fixture.authored_signal_generation(), generation + 1);
    let selected = fixture
        .home
        .world()
        .observation_port()
        .observe_root_product_branch()
        .unwrap();
    assert_eq!(selected.selected_commit().ordinal(), identity.commit);
    assert_eq!(
        selected.publication_attempt().unwrap().ordinal(),
        identity.attempt
    );
    assert_eq!(selected.reference_generation().get(), 1);
    predecessor.record(
        "WORTH_SIGNAL_TRANSITION_ITF_DIR",
        cut,
        cold,
        &fixture,
        &selected,
        None,
    );
    let fresh = fixture.evaluate_authored_conditional(&request, &selected);
    assert_eq!(fresh, 7);
    let (overlay, successor_key) = fixture.authored_conditional_overlay(&selected);
    assert_ne!(
        successor_key.schema_version_digest,
        predecessor_key.schema_version_digest
    );
    let recompute = |basis: &ProductBranchObservation| {
        Ok::<_, std::convert::Infallible>(fixture.evaluate_authored_conditional(&request, basis))
    };
    let check_miss = || {
        for key in [predecessor_key, successor_key] {
            assert_eq!(
                overlay.lookup_or_recompute(
                    0,
                    key,
                    &request,
                    |_| panic!("predecessor page must miss on the successor root"),
                    recompute,
                ),
                Ok(fresh)
            );
        }
    };
    check_miss();
    fixture
        .home
        .storage()
        .reclaim_within_budget(
            &request,
            worth_store_application::facade::PhysicalReclaimBudget::new(64, 16 << 20),
        )
        .unwrap();
    check_miss();
    overlay
        .persist(
            0,
            successor_key.disclosure_scope_key,
            &request,
            &[(successor_key, &fresh.to_be_bytes())],
        )
        .unwrap();
    drop(selected);
    close(fixture.home, &request);

    let fixture = open();
    let selected = fixture
        .home
        .world()
        .observation_port()
        .observe_root_product_branch()
        .unwrap();
    let (overlay, key) = fixture.authored_conditional_overlay(&selected);
    assert_eq!(key, successor_key);
    assert_eq!(
        overlay.lookup_or_recompute(
            0,
            key,
            &request,
            |value| Some(u64::from_be_bytes(value.try_into().ok()?)),
            |_| Err("successor page must be readmitted"),
        ),
        Ok(fresh)
    );
    drop(selected);
    close(fixture.home, &request);
}

fn recovered_original(fixture: &WorldHomeFixture) -> WorldRecoveredUnpublishedEffects {
    let world = fixture.home.world();
    let page = world
        .inspection_port()
        .recovery_page(None, NonZeroUsize::MIN)
        .unwrap();
    assert_eq!(page.rows().len(), 1);
    world
        .recovery_port()
        .inspect_recovered_effects(page.rows()[0].handle())
        .unwrap()
}

fn continue_original(
    fixture: &WorldHomeFixture,
    request: &ExecutionRequest<'_, '_>,
    mut claim: WorldRecoveredUnpublishedEffects,
    mut staged: Option<BridgePreparedAuthoredSignalLeg>,
    mut mismatched: Option<BridgePreparedAuthoredSignalLeg>,
) -> u64 {
    let contracts = target_contracts(fixture, request);
    let port = fixture.home.world().publication_port();
    let attempt = claim.attempt_identity().ordinal();
    let native = claim
        .native_receipt()
        .expect("the first owner already committed");
    let commit = claim.reserved_commit_identity().ordinal();
    let grant = fixture
        .home
        .admit_readmitted_home_program_transition_step(
            0,
            &claim,
            HomeProgramTransitionPlanDigest::from_recorded([7; 32]),
            1,
            contracts.target_meaning(request, 0).unwrap(),
            &[target_body_digest(request)],
            request,
        )
        .unwrap();
    let cancellation = RuntimeWorldCancellationSource::new();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    let continue_effect = |claim, staged: &mut Option<_>| {
        port.continue_home_transition_effect(
            request,
            grant.plan(),
            HomeProgramTransitionStepAssociation::from_recorded(grant.plan().identity(), 0),
            grant.original(),
            grant.admission(),
            claim,
            staged,
            &cancellation.token(),
            None,
        )
    };
    if mismatched.is_some() {
        let signal = fixture.authored_signal_generation();
        let world = fixture.home.world().observation_port();
        let predecessor = world.observe_root_product_branch().unwrap();
        claim = match continue_effect(claim, &mut mismatched) {
            WorldHomeTransitionEffectOutcome::Refused {
                cause:
                    WorldHomeTransitionEffectDenial::SignalContinuation(
                        WorldRecoveredContinuationDenial::SignalLeg(WorldSignalLegDenial::Bridge(
                            cause,
                        )),
                    ),
                custody,
            } if matches!(
                *cause,
                BridgeDurableDefinitionPublicationDenial::PlannedLegChanged
            ) =>
            {
                custody
            }
            other => panic!("the differing prepared leg must refuse: {other:?}"),
        };
        assert!(mismatched.is_some());
        assert_eq!(fixture.authored_signal_generation(), signal);
        assert_eq!(
            world
                .observe_root_product_branch()
                .unwrap()
                .selected_commit(),
            predecessor.selected_commit(),
        );
    }
    let publication = loop {
        assert!(
            std::time::Instant::now() < deadline,
            "the same original must finish"
        );
        match continue_effect(claim, &mut staged) {
            WorldHomeTransitionEffectOutcome::Continued(publication) => break publication,
            WorldHomeTransitionEffectOutcome::Pending(pending) => claim = pending,
            other => panic!("the authorized original must continue: {other:?}"),
        }
    };
    assert!(
        staged.is_none(),
        "the original must consume the admitted staging"
    );
    assert_eq!(publication.native_receipt(), &native);
    assert_eq!(publication.attempt_identity().ordinal(), attempt);
    assert_eq!(publication.after().selected_commit().ordinal(), commit);
    assert_ne!(
        publication
            .after()
            .basis()
            .signal_basis()
            .admission_identity(),
        publication
            .before()
            .basis()
            .signal_basis()
            .admission_identity(),
        "the product selects the actual Signal effect",
    );
    commit
}

fn target_contracts(
    fixture: &WorldHomeFixture,
    request: &ExecutionRequest<'_, '_>,
) -> PreparedRelationalHomeProgramContracts {
    let source = fixture
        .home
        .world()
        .observation_port()
        .observe_root_product_branch()
        .unwrap();
    fixture
        .home
        .relational()
        .runtime()
        .prepare_home_program_contracts(
            request,
            source.basis().relational_basis(),
            target_registry(),
            Vec::new(),
            Vec::new(),
        )
        .unwrap()
}

fn target_change() -> RelationalTransactionIntent {
    RelationalTransactionIntent::ordinary().with_schema_transition(proposed(), None)
}

fn target_body_digest(
    request: &ExecutionRequest<'_, '_>,
) -> worth_foundational::facade::HomeProgramTransitionBodyDigest {
    home_program_transition_body_digest(request, &target_change(), &[crate::batches::create(0)])
        .unwrap()
}
