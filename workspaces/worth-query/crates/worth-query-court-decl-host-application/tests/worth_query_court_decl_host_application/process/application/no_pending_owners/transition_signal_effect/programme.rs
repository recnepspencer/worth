//! The whole topology is the original's recoverable Signal leg.
use super::*;
use worth_query_testkit_application_oracle::{
    home_opening,
    world_home::{open_with_authored_programme, reference_programme_value},
};

#[test]
fn a_recorded_topology_upgrade_resumes_before_native() {
    recover_topology(InterruptedAfter::SignalPlan);
}

#[test]
fn a_recorded_topology_upgrade_recovers_after_native() {
    recover_topology(InterruptedAfter::Native);
}

#[test]
fn a_durable_topology_upgrade_survives_world_readmission() {
    recover_topology(InterruptedAfter::Signal);
}

fn recover_topology(cut: InterruptedAfter) {
    let directory = tempfile::tempdir().unwrap();
    let policy = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&policy);
    let a = open_with_authored_programme(
        home_opening::request(
            directory.path(),
            crate::workload::runtime_builder(crate::schema_transition::SOURCE),
        ),
        &execution,
    )
    .unwrap();
    drop(a.bootstrap_root(&execution));
    publish_runtime_definition(&a, &execution);
    let persisted_occurrence = a.authored_counter_occurrence(&execution);
    let source = select(&a);
    let original_value = a.demand_programme_value(&execution, &source);
    assert_eq!(original_value, 11);
    assert_eq!(
        original_value.to_be_bytes(),
        reference_programme_value(&execution, false).to_be_bytes()
    );
    drop(source);
    let source = select(&a);
    let predecessor = trace::Predecessor::observe(&a, &source);
    let predecessor_generation = source.reference_generation();
    let signal_generation = predecessor.signal_generation;
    assert_eq!(a.evaluate_authored_conditional(&execution, &source), 17);
    let (overlay, predecessor_key) = a.authored_programme_overlay(&source);
    overlay
        .persist(
            0,
            predecessor_key.disclosure_scope_key,
            &execution,
            &[(predecessor_key, &original_value.to_be_bytes())],
        )
        .unwrap();
    drop(source);
    close(a.home, &execution);

    let open = || {
        open_with_authored_programme(
            transition_opening::successor_request(directory.path()),
            &execution,
        )
        .unwrap()
    };
    let mut b = open();
    let source = select(&b);
    let topology = b
        .planned_programme_topology(&execution, &source)
        .expect("the target adds a static edge");
    let prepared = b.prepare_programme_signal_leg(&execution, &source, &topology);
    drop(source);
    let identity = interrupt_target(&mut b, &execution, cut, prepared);
    drop(b);

    let mut b = open();
    let recovered = recovered_original(&b);
    let cold = predecessor.cold_cut(&b, &recovered);
    let cold_topology = b.selects_programme_topology(&execution, &topology);
    assert_eq!(cold_topology, matches!(cut, InterruptedAfter::Signal));
    let cold_occurrence = b.authored_counter_occurrence(&execution);
    assert_eq!(cold_occurrence, persisted_occurrence);
    assert_eq!(recovered.attempt_identity().ordinal(), identity.attempt);
    assert_eq!(
        recovered.reserved_commit_identity().ordinal(),
        identity.commit
    );
    assert_eq!(select(&b).reference_generation(), predecessor_generation);
    assert_eq!(
        b.authored_signal_generation(),
        signal_generation + u64::from(matches!(cut, InterruptedAfter::Signal))
    );
    if matches!(cut, InterruptedAfter::SignalPlan) {
        drop(recovered);
        open_only::resume(&mut b, &execution, identity);
    } else {
        let (staged, mismatched) = if matches!(cut, InterruptedAfter::Native) {
            let source = select(&b);
            (
                Some(b.prepare_programme_signal_leg(&execution, &source, &topology)),
                Some(BridgePreparedAuthoredSignalLeg::Definition(
                    b.prepare_authored_conditional_change(&execution, 999),
                )),
            )
        } else {
            (None, None)
        };
        assert_eq!(
            continue_original(&b, &execution, recovered, staged, mismatched),
            identity.commit,
        );
    }
    let installed = select(&b);
    assert_eq!(installed.selected_commit().ordinal(), identity.commit);
    assert_eq!(b.authored_signal_generation(), signal_generation + 1);
    assert!(b
        .planned_programme_topology(&execution, &installed)
        .is_none());
    assert_eq!(b.evaluate_authored_conditional(&execution, &installed), 17);
    assert_eq!(
        b.authored_counter_occurrence(&execution),
        persisted_occurrence
    );
    drop(installed);
    close(b.home, &execution);

    let b = open();
    let installed = select(&b);
    assert_eq!(installed.selected_commit().ordinal(), identity.commit);
    assert!(b
        .planned_programme_topology(&execution, &installed)
        .is_none());
    assert_eq!(b.evaluate_authored_conditional(&execution, &installed), 17);
    assert_eq!(
        b.authored_counter_occurrence(&execution),
        persisted_occurrence
    );
    let finished_topology = b.selects_programme_topology(&execution, &topology);
    assert!(finished_topology);
    predecessor.record(
        "WORTH_SIGNAL_PROGRAMME_ITF_DIR",
        cut,
        cold,
        &b,
        &installed,
        Some((
            trace::ProgrammeObservation {
                topology: cold_topology,
                staging_refused: false,
                occurrence_preserved: cold_occurrence == persisted_occurrence,
            },
            trace::ProgrammeObservation {
                topology: finished_topology,
                staging_refused: matches!(cut, InterruptedAfter::Native),
                occurrence_preserved: b.authored_counter_occurrence(&execution)
                    == persisted_occurrence,
            },
        )),
    );
    let (overlay, cold_key) = b.authored_programme_overlay(&installed);
    assert_ne!(
        cold_key.schema_version_digest,
        predecessor_key.schema_version_digest
    );
    let value = overlay
        .lookup_or_recompute(
            0,
            predecessor_key,
            &execution,
            |_| panic!("the predecessor page has a superseded schema"),
            |source| {
                Ok::<_, std::convert::Infallible>(b.demand_programme_value(&execution, source))
            },
        )
        .unwrap();
    assert_eq!(value, 42);
    assert_eq!(
        value.to_be_bytes(),
        reference_programme_value(&execution, true).to_be_bytes()
    );
    drop(installed);

    let installed = select(&b);
    let (overlay, successor_key) = b.authored_programme_overlay(&installed);
    overlay
        .persist(
            0,
            successor_key.disclosure_scope_key,
            &execution,
            &[(successor_key, &value.to_be_bytes())],
        )
        .unwrap();
    b.home
        .storage()
        .reclaim_within_budget(
            &execution,
            worth_store_application::facade::PhysicalReclaimBudget::new(64, 16 << 20),
        )
        .unwrap();
    drop(installed);
    close(b.home, &execution);

    let b = open();
    let installed = select(&b);
    let (overlay, key) = b.authored_programme_overlay(&installed);
    assert_eq!(key, successor_key);
    assert_eq!(
        overlay.lookup_or_recompute(
            0,
            key,
            &execution,
            |value| Some(u64::from_be_bytes(value.try_into().ok()?)),
            |_| Err("the successor overlay should still be present"),
        ),
        Ok(value),
    );
    drop(installed);
    close(b.home, &execution);
}

fn publish_runtime_definition(fixture: &WorldHomeFixture, execution: &ExecutionRequest<'_, '_>) {
    let source = select(fixture);
    let token = RuntimeWorldCancellationSource::new().token();
    let port = fixture.home.world().publication_port();
    let mut outcome = port
        .prepare_query_publication_with_signal(
            execution,
            source.clone(),
            fixture.admit_initial_program_source(&source),
            None,
            &token,
            None,
        )
        .unwrap()
        .advance(execution);
    let open = loop {
        execution.consult().unwrap();
        match outcome {
            WorldOpenAttemptOutcome::Opened(open) => break open,
            WorldOpenAttemptOutcome::Pending(pending) => outcome = pending.advance(execution),
            other => panic!("the authored definition opens: {other:?}"),
        }
    };
    let definition = fixture.prepare_authored_conditional_change(execution, 17);
    let outcome = port.publish_durable_bridge_conditional_definition(
        *execution,
        open.prepare_signal_only(execution).unwrap(),
        definition,
        &token,
    );
    let RuntimeWorldConditionalDefinitionPublicationOutcome::Performed { publication, .. } =
        outcome
    else {
        panic!("the runtime-authored definition must publish");
    };
    drop(publication.consume());
}

fn select(home: &WorldHomeFixture) -> ProductBranchObservation {
    home.home
        .world()
        .observation_port()
        .observe_root_product_branch()
        .unwrap()
}
