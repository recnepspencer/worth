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
use worth_relational::facade::{
    indexes::DerivedIndexMaintenanceBudget,
    mvcc::{RelationalCallerAssociation, RelationalTransactionIntent},
    runtime::{
        home_program_transition_body_digest, PreparedRelationalHomeProgramContracts,
        RelationalHomeProgramStepContracts,
    },
};
use worth_runtime_world::facade::*;
use worth_store_testkit_application_oracle::world_home::{
    open_with_authored_conditional, WorldHomeFixture,
};

#[derive(Clone, Copy)]
enum InterruptedAfter {
    Native,
    Signal,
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
        worth_store_testkit_application_oracle::home_opening::request(
            directory.path(),
            crate::workload::runtime_builder(crate::schema_transition::SOURCE),
        ),
        &request,
    )
    .unwrap();
    let root = fixture.bootstrap_root(&request);
    let before = root.product_branch();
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
    let generation = fixture.authored_signal_generation();
    close(fixture.home, &request);

    let open = || {
        open_with_authored_conditional(
            transition_opening::successor_request(directory.path()),
            &request,
        )
        .unwrap()
    };
    let mut fixture = open();
    let attempt = interrupt_target(&mut fixture, &request, cut);
    let selected = fixture
        .home
        .world()
        .observation_port()
        .observe_root_product_branch()
        .unwrap();
    assert_eq!(selected.reference_generation().get(), 0);
    drop((selected, fixture));

    let fixture = open();
    assert_eq!(
        fixture.authored_signal_generation(),
        generation + u64::from(matches!(cut, InterruptedAfter::Signal)),
    );
    let commit = continue_original(&fixture, &request, attempt);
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
    assert_eq!(selected.selected_commit().ordinal(), commit);
    assert_eq!(selected.publication_attempt().unwrap().ordinal(), attempt);
    assert_eq!(selected.reference_generation().get(), 1);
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

fn interrupt_target(
    fixture: &mut WorldHomeFixture,
    request: &ExecutionRequest<'_, '_>,
    cut: InterruptedAfter,
) -> u64 {
    let contracts = target_contracts(fixture, request);
    let source = original::commit_intent_with_body_roster(
        fixture,
        &contracts,
        request,
        &[target_body_digest(request)],
    );
    let mut grant = fixture
        .home
        .admit_home_program_transition_step(0, &source, request)
        .unwrap();
    let reservation = grant.take_reservation().unwrap();
    let cancellation = RuntimeWorldCancellationSource::new();
    let port = fixture.home.world().publication_port();
    let change = target_change();
    let pending = port
        .prepare_home_transition_step(
            request,
            source.clone(),
            fixture.admit_initial_program_source(&source),
            CompositeComponentIntent::relational_and_signal(change),
            grant.plan(),
            grant.original(),
            reservation,
            grant.admission(),
            &cancellation.token(),
            None,
        )
        .unwrap();
    let mut outcome = pending.advance(request);
    let opened = loop {
        request.consult().unwrap();
        match outcome {
            WorldOpenAttemptOutcome::Opened(opened) => break opened,
            WorldOpenAttemptOutcome::Pending(pending) => outcome = pending.advance(request),
            other => panic!("the mixed transition open must commit: {other:?}"),
        }
    };
    let attempt = opened.attempt_identity().ordinal();
    let native = fixture.home.relational().runtime();
    let association =
        RelationalCallerAssociation::from_bytes(opened.caller_association_bytes()).unwrap();
    let mut transaction = native
        .begin_home_program_step(
            request,
            source.basis().relational_basis(),
            RelationalHomeProgramStepContracts::Target {
                contracts: &contracts,
                transition: Some((proposed(), None)),
            },
            grant.plan(),
            HomeProgramTransitionStepAssociation::from_recorded(grant.plan().identity(), 0),
            grant.original(),
            &association,
            grant.admission(),
            DerivedIndexMaintenanceBudget {
                maximum_work_units: None,
                maximum_cold_record_slots: None,
                maximum_derived_rows: None,
            },
        )
        .unwrap();
    transaction
        .push_batch(crate::batches::create(0), request.allocation_policy())
        .unwrap();
    let proposal = transaction.validate(request, native).unwrap();
    let prepared = opened
        .prepare_signal(native, request, Some(proposal))
        .unwrap();
    let definition = fixture.prepare_authored_conditional_change(request, 7);
    let token = cancellation.token();
    let control = port.world_operation_control_for_test().unwrap();
    let publish = move || {
        let mut outcome = port.execute_durable_authored_conditional_definition(
            *request, prepared, definition, &token,
        );
        while let WorldDurablePublicationOutcome::Pending(pending) = outcome {
            outcome = pending.advance(request);
        }
        outcome
    };
    let outcome = std::thread::scope(|scope| {
        let timeout = Duration::from_secs(30);
        if matches!(cut, InterruptedAfter::Signal) {
            let pause = control.pause_before_product_compare_for_test(NonZeroUsize::MIN);
            let publishing = scope.spawn(publish);
            assert!(pause.wait_until_reached(timeout));
            cancellation.cancel();
            pause.release();
            publishing.join().unwrap()
        } else {
            let pause = fixture.pause_before_authored_signal_write();
            let publishing = scope.spawn(publish);
            assert!(pause.wait_until_reached(timeout));
            cancellation.cancel();
            pause.release();
            publishing.join().unwrap()
        }
    });
    assert!(
        matches!(
            outcome,
            WorldDurablePublicationOutcome::ProductUnpublished(_)
                | WorldDurablePublicationOutcome::RecoveryRequired { .. }
        ),
        "{outcome:?}"
    );
    attempt
}

fn continue_original(
    fixture: &WorldHomeFixture,
    request: &ExecutionRequest<'_, '_>,
    attempt: u64,
) -> u64 {
    let contracts = target_contracts(fixture, request);
    let world = fixture.home.world();
    let page = world
        .inspection_port()
        .recovery_page(None, NonZeroUsize::MIN)
        .unwrap();
    assert_eq!(page.rows().len(), 1);
    let recovery = world.recovery_port();
    let mut claim = recovery
        .inspect_recovered_effects(page.rows()[0].handle())
        .unwrap();
    assert_eq!(claim.attempt_identity().ordinal(), attempt);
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
    let port = world.publication_port();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    let publication = loop {
        assert!(
            std::time::Instant::now() < deadline,
            "the same original must finish"
        );
        match port.continue_home_transition_effect(
            request,
            grant.plan(),
            HomeProgramTransitionStepAssociation::from_recorded(grant.plan().identity(), 0),
            grant.original(),
            grant.admission(),
            claim,
            &cancellation.token(),
            None,
        ) {
            WorldHomeTransitionEffectOutcome::Continued(publication) => break publication,
            WorldHomeTransitionEffectOutcome::Pending(pending) => claim = pending,
            other => panic!("the authorized original must continue: {other:?}"),
        }
    };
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
