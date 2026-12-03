//! A real conditional source commits through the Home's governed Query action.
use super::*;
use worth_foundational::facade::{AspectKey, AspectValue, ContractValidatedAspectValueView};
use worth_query_host::facade::{
    writeback::{
        BridgeWritebackEffectClass, BridgeWritebackEffectIntent, BridgeWritebackIdempotenceClass,
        BridgeWritebackLoopDisposition, BridgeWritebackOutcomeClass, TruthWritebackRequest,
    },
    PreviewMode,
};
use worth_query_testkit_host::facade::host::temporal_conditional_operation::{
    schema::current_read::TemporalIntentReadRequest,
    writeback_grant::{SummaryDenial, WriteSummary},
};
use worth_runtime_bridge::facade::BridgeWritebackErrorKind;

fn effect(text: &str) -> BridgeWritebackEffectIntent {
    BridgeWritebackEffectIntent::validated_scalar_patch(
        BridgeWritebackEffectClass::AspectReconciliation,
        AspectKey::new("conditional-summary").unwrap(),
        AspectValue::String(text.into()),
    )
    .unwrap()
}

fn mutation(request: &TruthWritebackRequest) -> Option<WriteSummary> {
    let (_, value) = request
        .effect_intent()
        .authoritative_patch()
        .whole_aspect_sets()
        .next()?;
    let ContractValidatedAspectValueView::Scalar(AspectValue::String(text)) = value.view() else {
        return None;
    };
    Some(WriteSummary {
        intent: "intent-1".to_owned(),
        text: text.raw_text()?.to_owned(),
        revoke: false,
        gate: None,
        shared_gate: None,
        rearm_at_revision: None,
    })
}

#[test]
fn conditional_clock_writeback_commits_replays_fences_feedback_and_readmits_revocation() {
    use primary_graph::WorthQueryConditionalClockObservationOutcome::Accepted;
    use BridgeWritebackOutcomeClass::{AuthoritativeCommit, CanonicalNoop};

    let lease = checkpoint_capture::lease(128 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let home = with_bootstrap_advancement_from_request(execution, |phase| {
        temporal::directory::writeback_memory_request().open_in_advancement(&phase)
    })
    .unwrap()
    .unwrap();

    let app = home.runtime();
    let installed = app.conditional::<TemporalConditional>().unwrap();
    let clock = &installed.as_ref().as_ref().unwrap().clock;
    let scope = temporal::request_scope();
    let principal = temporal::block_on(
        temporal::admit_identity_adapter(app.installed_schema()).authenticate((), &scope),
    )
    .unwrap();
    let session = home.session(&principal);
    let authority = session
        .truth_writeback_authority(mutation, |denial| {
            matches!(denial, SummaryDenial::Unchanged)
        })
        .unwrap();
    let select = |branch| {
        app.with_host_advancement(|phase| app.on_branch(branch).select(&phase).unwrap())
            .unwrap()
    };

    let mut port = select(app.current_world())
        .conditional_clock(&execution, clock)
        .unwrap();
    let Accepted(observed) = port.observe_for_writeback(&execution) else {
        panic!("the canonical clock did not accept its observation");
    };
    assert_eq!(observed.committed_operation_count(), 1);
    let [source] = observed.writeback_sources() else {
        panic!("the canonical wake must issue exactly one writeback source");
    };
    drop(port);

    let policy = BridgeWritebackIdempotenceClass::RequireSemanticNoopSuppression;
    let prepared = authority
        .prepare_conditional(source, effect("calculated"), policy)
        .unwrap();
    let drifted = authority
        .prepare_conditional(source, effect("different"), policy)
        .unwrap();
    let read = || {
        session
            .query(TemporalIntentReadRequest {
                identity: "intent-1".into(),
            })
            .unwrap()
    };
    let selected_commit = || session.pin_snapshot().unwrap().selected_commit().clone();
    assert_eq!(read()[0].input, "payload");
    let before = selected_commit();
    let receipt = authority.writeback_conditional(&prepared, None).unwrap();
    assert_eq!(receipt.outcome.outcome_class(), AuthoritativeCommit);
    assert!(receipt.authority.is_some());
    assert_eq!(read()[0].input, "calculated");
    let committed = selected_commit();
    assert_ne!(committed, before);

    let replay = authority.writeback_conditional(&prepared, None).unwrap();
    assert_eq!(replay.outcome.outcome_class(), CanonicalNoop);
    assert_eq!(selected_commit(), committed);

    let feedback = receipt
        .feedback_context()
        .expect("the native commit issues feedback");
    let suppressed = authority
        .writeback_conditional(&prepared, Some(&feedback))
        .unwrap();
    assert_eq!(suppressed.outcome.outcome_class(), CanonicalNoop);
    assert_eq!(
        suppressed.loop_prevention.disposition(),
        BridgeWritebackLoopDisposition::CanonicalNoop
    );
    assert!(suppressed.authority.is_none());
    let unsafe_loop = authority
        .writeback_conditional(&drifted, Some(&feedback))
        .err()
        .unwrap();
    assert_eq!(
        unsafe_loop.kind(),
        BridgeWritebackErrorKind::InvariantRejected
    );
    assert!(unsafe_loop.to_string().contains("unsafe bridge feedback"));
    assert_eq!(selected_commit(), committed);
    assert_eq!(read()[0].input, "calculated");

    session
        .run_governed_with_key(
            WriteSummary {
                intent: "intent-1".into(),
                text: String::new(),
                revoke: true,
                gate: None,
                shared_gate: None,
                rearm_at_revision: None,
            },
            &9001,
        )
        .unwrap();
    let revoked = selected_commit();
    assert_ne!(revoked, committed);
    let denied = authority
        .writeback_conditional(&prepared, None)
        .err()
        .unwrap();
    assert_eq!(denied.kind(), BridgeWritebackErrorKind::AuthorityDenied);
    assert_eq!(selected_commit(), revoked);
    assert_eq!(read()[0].input, "calculated");
}

#[test]
fn conditional_clock_writeback_issues_no_source_for_a_preview_commit() {
    use primary_graph::WorthQueryConditionalClockObservationOutcome::Accepted;

    let lease = checkpoint_capture::lease(128 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let home = with_bootstrap_advancement_from_request(execution, |phase| {
        temporal::directory::memory_request().open_in_advancement(&phase)
    })
    .unwrap()
    .unwrap();
    let app = home.runtime();
    let installed = app.conditional::<TemporalConditional>().unwrap();
    let clock = &installed.as_ref().as_ref().unwrap().clock;
    let select = |branch| {
        app.with_host_advancement(|phase| app.on_branch(branch).select(&phase).unwrap())
            .unwrap()
    };
    let preview = home
        .fork_preview("preview writeback", PreviewMode::Both)
        .unwrap();
    let mut port = select(preview.branch().unwrap())
        .conditional_clock(&execution, clock)
        .unwrap();
    let Accepted(preview_observed) = port.observe_for_writeback(&execution) else {
        panic!("the preview clock did not accept its observation");
    };
    assert_eq!(preview_observed.committed_operation_count(), 1);
    assert!(preview_observed.writeback_sources().is_empty());
}

#[test]
fn committed_writeback_is_correlated_from_the_next_native_snapshot_without_a_feedback_token() {
    use primary_graph::WorthQueryConditionalClockObservationOutcome::Accepted;
    use BridgeWritebackOutcomeClass::{AuthoritativeCommit, CanonicalNoop};
    let lease = checkpoint_capture::lease(128 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let home = with_bootstrap_advancement_from_request(execution, |phase| {
        temporal::directory::writeback_memory_request().open_in_advancement(&phase)
    })
    .unwrap()
    .unwrap();
    let app = home.runtime();
    let installed = app.conditional::<TemporalConditional>().unwrap();
    let clock = &installed.as_ref().as_ref().unwrap().clock;
    let scope = temporal::request_scope();
    let principal = temporal::block_on(
        temporal::admit_identity_adapter(app.installed_schema()).authenticate((), &scope),
    )
    .unwrap();
    let session = home.session(&principal);
    let authority = session
        .truth_writeback_authority(
            |request| {
                let mut intent = mutation(request)?;
                intent.rearm_at_revision = Some(3);
                Some(intent)
            },
            |_| false,
        )
        .unwrap();
    let observe_source = || {
        let selected = app
            .with_host_advancement(|phase| {
                app.on_branch(app.current_world()).select(&phase).unwrap()
            })
            .unwrap();
        let mut port = selected.conditional_clock(&execution, clock).unwrap();
        let Accepted(observed) = port.observe_for_writeback(&execution) else {
            panic!("expected an admitted clock observation");
        };
        let [source] = observed.writeback_sources() else {
            panic!("expected an evaluated writeback source");
        };
        source.clone()
    };
    let policy = BridgeWritebackIdempotenceClass::RequireSemanticNoopSuppression;
    let first = authority
        .prepare_conditional(&observe_source(), effect("calculated"), policy)
        .unwrap();
    let committed = authority.writeback_conditional(&first, None).unwrap();
    assert_eq!(committed.outcome.outcome_class(), AuthoritativeCommit);

    let reentrant = observe_source();
    let before = session.pin_snapshot().unwrap().selected_commit().clone();
    let same = authority
        .prepare_conditional(&reentrant, effect("calculated"), policy)
        .unwrap();
    let result = authority.writeback_conditional(&same, None).unwrap();
    assert_eq!(result.outcome.outcome_class(), CanonicalNoop);
    assert_eq!(
        result.loop_prevention.disposition(),
        BridgeWritebackLoopDisposition::CanonicalNoop
    );
    assert!(
        result.authority.is_none(),
        "Bridge must suppress before Query dispatch"
    );

    let drifted = authority
        .prepare_conditional(&reentrant, effect("different"), policy)
        .unwrap();
    let denied = authority
        .writeback_conditional(&drifted, None)
        .err()
        .unwrap();
    assert_eq!(denied.kind(), BridgeWritebackErrorKind::InvariantRejected);
    assert!(denied.to_string().contains("unsafe bridge feedback"));
    assert_eq!(session.pin_snapshot().unwrap().selected_commit(), &before);
}

#[test]
fn adopted_memory_and_directory_heads_accept_authoritative_writeback() {
    let path = fixture::location();
    let lease = checkpoint_capture::lease(128 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let open = |directory| {
        with_bootstrap_advancement_from_request(execution, |phase| {
            let request = if directory {
                temporal::directory::writeback_directory_request(path.clone())
            } else {
                temporal::directory::writeback_memory_request()
            };
            request.open_in_advancement(&phase)
        })
        .unwrap()
        .expect("the actual Home opens")
    };
    for directory in [false, true] {
        let home = open(directory);
        let scope = temporal::request_scope();
        let principal = temporal::block_on(
            temporal::admit_identity_adapter(home.runtime().installed_schema())
                .authenticate((), &scope),
        )
        .unwrap();
        let preview = home
            .fork_preview("preview writeback adoption", PreviewMode::RelationalOnly)
            .unwrap();
        let adopted = preview.branch().unwrap();
        home.session(&principal)
            .on_branch(adopted)
            .run_governed_with_key(
                WriteSummary {
                    intent: "intent-1".to_owned(),
                    text: "preview-edit".to_owned(),
                    revoke: false,
                    gate: None,
                    shared_gate: None,
                    rearm_at_revision: None,
                },
                &9201,
            )
            .unwrap();
        home.adopt_preview(preview)
            .expect("World adopts the changed preview");
        assert_eq!(home.runtime().current_world(), adopted);
        commit_adopted_writeback(&home, &principal, &execution);
        if directory {
            home.close(&execution)
                .expect("close the adopted Directory Home")
                .reclaim();
        }
    }
    let home = open(true);
    let scope = temporal::request_scope();
    let principal = temporal::block_on(
        temporal::admit_identity_adapter(home.runtime().installed_schema())
            .authenticate((), &scope),
    )
    .unwrap();
    assert_eq!(
        home.session(principal)
            .query(TemporalIntentReadRequest {
                identity: "intent-1".into()
            })
            .unwrap()[0]
            .input,
        "from-adopted-head"
    );
    home.close(&execution)
        .expect("close reopened Home")
        .reclaim();
    std::fs::remove_dir_all(path).unwrap();
}

fn commit_adopted_writeback(
    home: &Home,
    principal: &worth_query_host::facade::admission::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal<TemporalHostSchema>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) {
    let app = home.runtime();
    let clock = app.conditional::<TemporalConditional>().unwrap();
    let clock = &clock.as_ref().as_ref().unwrap().clock;
    let selected = app
        .with_host_advancement(|phase| app.on_branch(app.current_world()).select(&phase).unwrap())
        .unwrap();
    let mut port = selected.conditional_clock(execution, clock).unwrap();
    let primary_graph::WorthQueryConditionalClockObservationOutcome::Accepted(observed) =
        port.observe_for_writeback(execution)
    else {
        panic!("the adopted branch accepts the canonical clock observation");
    };
    let [source] = observed.writeback_sources() else {
        panic!("the adopted branch issues authoritative writeback");
    };
    drop(port);
    let session = home.session(principal);
    let authority = session
        .truth_writeback_authority(mutation, |_| false)
        .unwrap();
    let prepared = authority
        .prepare_conditional(
            source,
            effect("from-adopted-head"),
            BridgeWritebackIdempotenceClass::RequireSemanticNoopSuppression,
        )
        .unwrap();
    let receipt = authority
        .writeback_conditional(&prepared, None)
        .expect("writeback commits on adopted root");
    assert_eq!(
        receipt.outcome.outcome_class(),
        BridgeWritebackOutcomeClass::AuthoritativeCommit
    );
    assert_eq!(
        session
            .query(TemporalIntentReadRequest {
                identity: "intent-1".into()
            })
            .unwrap()[0]
            .input,
        "from-adopted-head"
    );
}
