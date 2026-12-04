//! A preview adoption and its next authoritative writeback on both media.
use worth_query_host::facade::diagnostics::{TransactionKind, TransactionTapConfig};

use super::*;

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
        let tap = home
            .diagnostics()
            .subscribe_transactions(TransactionTapConfig::bounded(8).unwrap(), || {})
            .unwrap();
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
        let adopted_head = *home
            .session(&principal)
            .pin_snapshot()
            .unwrap()
            .selected_commit();
        commit_adopted_writeback(&home, &principal, &execution);
        let events = tap.drain_since(0).events;
        assert!(
            events.iter().map(|event| event.seq).eq(1..=3),
            "{events:#?}"
        );
        assert_eq!(events[0].kind, TransactionKind::Action);
        assert_eq!(events[1].operation_id, "adopt_preview");
        assert_eq!(
            events[1].resulting_head.unwrap().selected_commit(),
            &adopted_head
        );
        assert_eq!(events[2].kind, TransactionKind::Writeback);
        let session = home.session(&principal);
        let snapshot = session.pin_snapshot().unwrap();
        assert_eq!(
            events[2].resulting_head.unwrap().selected_commit(),
            snapshot.selected_commit()
        );
        drop(snapshot);
        drop(session);
        drop(tap);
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
