//! Verified resource completion through Bridge and the installed Query action.
use super::*;
use worth_foundational::facade::{AspectKey, AspectValue, ContractValidatedAspectValueView};
use worth_query_host::facade::writeback::*;
use worth_query_testkit_certification_operation::facade::certification::source_only::capability::{
    program::Original, readback::ReadRetention, resources::grant_status::SetStatus,
};

fn effect(value: &u64) -> Option<BridgeWritebackEffectIntent> {
    Some(
        BridgeWritebackEffectIntent::validated_scalar_patch(
            BridgeWritebackEffectClass::ProjectedStateDiff,
            AspectKey::new("retention-days").unwrap(),
            AspectValue::String(value.to_string().into()),
        )
        .unwrap(),
    )
}

fn mutation(request: &TruthWritebackRequest) -> Option<Original> {
    let patch = request.effect_intent().authoritative_patch();
    let (_, value) = patch.whole_aspect_sets().next()?;
    let ContractValidatedAspectValueView::Scalar(AspectValue::String(days)) = value.view() else {
        return None;
    };
    Some(Original {
        input: SetRetentionInput {
            identity: DOCUMENT_IDENTITY.to_owned(),
            retention_days: days.raw_text()?.parse().ok()?,
        },
    })
}

#[test]
fn actual_resource_writeback_suppresses_noop_replays_and_readmits_revoked_grant() {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let directory = std::env::temp_dir().join(format!(
        "worth-async-writeback-{}-{unique}",
        std::process::id()
    ));
    let contacts = Arc::new(Contacts::default());
    let allocation = worth_execution::SerialMemoryBudget::new(Some(256 << 20));
    let cancellation = worth_execution::CancellationSource::new();
    let host_request =
        worth_execution::SerialRequest::from_memory(allocation, cancellation.token(), None);
    let execution = worth_execution::ExecutionRequest::serial(&host_request);
    let home = with_bootstrap_advancement_from_request(execution, |phase| {
        request(
            directory.clone(),
            contacts.clone(),
            Arc::new(AtomicUsize::new(0)),
        )
        .open_in_advancement(&phase)
    })
    .unwrap()
    .unwrap();

    let scope = request_scope();
    let actor = authenticate(&home, 1, &scope);
    let issuer = authenticate(&home, 2, &scope);
    let session = home.session(&actor);
    let authority = session
        .truth_writeback_authority(mutation, |denial| {
            matches!(denial, SetRetentionDenial::RetentionUnchanged)
        })
        .unwrap();
    let main = home.primary_graph();
    let resources = main.application_resources(&actor, &scope, main.current_world());

    let mut noop = resources
        .start::<Resource>(41)
        .unwrap_or_else(|stop| panic!("{:?}", stop.into_parts().1));
    contacts.resource.send(0, 7).unwrap();
    resources.advance(&mut noop).unwrap();
    let staged = resources
        .prepare_result_writeback_governed(
            &noop.receipt(),
            metadata_access(&home, &actor, &scope),
            None,
            effect,
        )
        .unwrap()
        .unwrap();
    let before = session.pin_snapshot().unwrap().selected_commit().clone();
    assert!(matches!(
        authority.writeback_resource(&staged),
        BridgeAsyncWritebackCommitReport::Noop(_)
    ));
    assert_eq!(session.pin_snapshot().unwrap().selected_commit(), &before);
    drop(staged);
    resources.close(&mut noop).unwrap();

    let mut changing = resources
        .start::<Resource>(42)
        .unwrap_or_else(|stop| panic!("{:?}", stop.into_parts().1));
    contacts.resource.send(1, 23).unwrap();
    resources.advance(&mut changing).unwrap();
    let staged = resources
        .prepare_result_writeback_governed(
            &changing.receipt(),
            metadata_access(&home, &actor, &scope),
            None,
            effect,
        )
        .unwrap()
        .unwrap();
    let preview = home
        .fork_preview("writeback-denied", PreviewMode::RelationalOnly)
        .unwrap();
    let preview_session = session.clone().on_branch(preview.branch().unwrap());
    let preview_authority = preview_session
        .truth_writeback_authority(mutation, |_| false)
        .unwrap();
    let preview_denial = preview_authority.writeback_resource(&staged);
    let preview_denial = preview_denial
        .rejected()
        .unwrap()
        .authority_denial()
        .unwrap();
    assert_eq!(
        preview_denial.kind(),
        BridgeWritebackErrorKind::PreviewWritebackRejected
    );
    drop(preview_authority);
    drop(preview_session);
    preview.discard(&home).unwrap();
    assert_eq!(session.pin_snapshot().unwrap().selected_commit(), &before);

    let result = authority.writeback_resource(&staged);
    let committed = result.committed().expect("governed Query action committed");
    assert_eq!(
        committed
            .causality_transfer()
            .authoritative_artifact_digest(),
        committed
            .authority_receipt()
            .authoritative_artifact_digest()
    );
    let rows = session
        .query(ReadRetention {
            identity: DOCUMENT_IDENTITY.to_owned(),
        })
        .unwrap();
    assert_eq!(rows[0].retention_days, 23);
    let changed = session.pin_snapshot().unwrap().selected_commit().clone();
    assert_ne!(before, changed);
    assert!(matches!(
        authority.writeback_resource(&staged),
        BridgeAsyncWritebackCommitReport::Noop(_)
    ));
    assert_eq!(session.pin_snapshot().unwrap().selected_commit(), &changed);

    home.session(&issuer)
        .run_with_key(
            SetStatus {
                identity: "source-child".to_owned(),
                active: false,
            },
            &9001,
        )
        .unwrap();
    let revoked = session.pin_snapshot().unwrap().selected_commit().clone();
    let denied = authority.writeback_resource(&staged);
    let refusal = denied.rejected().unwrap().authority_denial().unwrap();
    assert_eq!(refusal.kind(), BridgeWritebackErrorKind::AuthorityDenied);
    assert!(std::error::Error::source(refusal).is_some());
    assert!(refusal.authority_denial().is_some());
    assert_eq!(session.pin_snapshot().unwrap().selected_commit(), &revoked);

    drop(result);
    drop(staged);
    resources.close(&mut changing).unwrap();
    drop(authority);
    drop(session);
    home.close(&execution).unwrap().reclaim();
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn resource_completion_and_writeback_follow_intersecting_native_touches() {
    use worth_query_testkit_certification_operation::facade::certification::source_only::capability::resources::definition::{
        DependencyResource, HiddenDependencyResource,
    };
    use worth_query_host::facade::writeback::BridgeAsyncBasisCurrencyOutcome::SupersededByRelationalCommit;

    let directory = std::env::temp_dir().join(format!(
        "worth-resource-currency-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
    ));
    let contacts = Arc::new(Contacts::default());
    let allocation = worth_execution::SerialMemoryBudget::new(Some(256 << 20));
    let cancellation = worth_execution::CancellationSource::new();
    let host_request =
        worth_execution::SerialRequest::from_memory(allocation, cancellation.token(), None);
    let execution = worth_execution::ExecutionRequest::serial(&host_request);
    let home = with_bootstrap_advancement_from_request(execution, |phase| {
        request(
            directory.clone(),
            contacts.clone(),
            Arc::new(AtomicUsize::new(0)),
        )
        .open_in_advancement(&phase)
    })
    .unwrap()
    .unwrap();

    let scope = request_scope();
    let actor = authenticate(&home, 1, &scope);
    let issuer = authenticate(&home, 2, &scope);
    let session = home.session(&actor);
    let graph = home.primary_graph();
    let resources = graph.application_resources(&actor, &scope, graph.current_world());
    let metadata = || metadata_access(&home, &actor, &scope);
    let write = |retention_days, key| {
        session
            .run_governed_with_key(
                Original {
                    input: SetRetentionInput {
                        identity: DOCUMENT_IDENTITY.to_owned(),
                        retention_days,
                    },
                },
                &key,
            )
            .unwrap()
            .receipt()
            .commit_reference()
            .commit_id
    };

    let c1 = write(8, 8001);
    let mut keep = resources
        .start::<DependencyResource>(41)
        .unwrap_or_else(|stop| panic!("{:?}", stop.into_parts().1));
    let unrelated_receipt = home
        .session(&issuer)
        .run_with_key(
            SetStatus {
                identity: "issuer-revoke".into(),
                active: false,
            },
            &9001,
        )
        .unwrap();
    let unrelated = unrelated_receipt.receipt().commit_reference().commit_id;
    drop(unrelated_receipt);
    contacts.resource.send(0, 17).unwrap();
    resources.advance(&mut keep).unwrap();
    assert_eq!(
        resources
            .state_governed(&keep.receipt(), metadata())
            .unwrap(),
        WorthQueryResourceState::ResultCommitted
    );

    let staged = resources
        .prepare_result_writeback_governed(&keep.receipt(), metadata(), None, effect)
        .unwrap()
        .unwrap();
    let mut hide = resources
        .start::<HiddenDependencyResource>(42)
        .unwrap_or_else(|stop| panic!("{:?}", stop.into_parts().1));
    contacts.resource.send(1, 19).unwrap();
    resources.advance(&mut hide).unwrap();

    let c2 = write(9, 8002);
    for (state, expected) in [
        (
            resources
                .state_governed(&keep.receipt(), metadata())
                .unwrap(),
            c1,
        ),
        (
            resources
                .state_governed(&hide.receipt(), metadata())
                .unwrap(),
            unrelated,
        ),
    ] {
        let WorthQueryResourceState::RevalidationPending(SupersededByRelationalCommit {
            request_commit: Some(original),
            current_commit,
            ..
        }) = state
        else {
            panic!("expected automatic revalidation, got {state:?}");
        };
        assert_eq!((original, current_commit), (expected, c2));
    }
    assert_eq!(
        resources
            .with_result_governed(&keep.receipt(), metadata(), |value| *value)
            .unwrap(),
        Some(17)
    );
    assert_eq!(
        resources
            .with_result_governed(&hide.receipt(), metadata(), |value| *value)
            .unwrap(),
        None
    );
    let authority = session
        .truth_writeback_authority(mutation, |_| false)
        .unwrap();
    let denied = authority.writeback_resource(&staged);
    let refusal = denied.rejected().unwrap().authority_denial().unwrap();
    assert_eq!(refusal.kind(), BridgeWritebackErrorKind::StaleTruthBasis);
    assert_eq!(
        session
            .query(ReadRetention {
                identity: DOCUMENT_IDENTITY.to_owned()
            })
            .unwrap()[0]
            .retention_days,
        9
    );
    resources.close(&mut keep).unwrap();
    resources.close(&mut hide).unwrap();

    let mut inflight = resources
        .start::<DependencyResource>(43)
        .unwrap_or_else(|stop| panic!("{:?}", stop.into_parts().1));
    let c3 = write(10, 8003);
    contacts.resource.send(2, 29).unwrap();
    let refused = resources.advance(&mut inflight).unwrap_err();
    assert_eq!(refused.kind(), WorthQueryResourceStopKind::Completion);
    assert!(
        refused.bridge_completion_report().is_some()
            || refused.bridge_completion_rejection().is_some()
    );
    assert!(
        matches!(resources.state_governed(&inflight.receipt(), metadata()).unwrap(),
        WorthQueryResourceState::RevalidationPending(SupersededByRelationalCommit {
            request_commit: Some(original), current_commit, ..
        }) if original == c2 && current_commit == c3)
    );
    assert_eq!(
        resources
            .with_result_governed(&inflight.receipt(), metadata(), |value| *value)
            .unwrap(),
        None
    );
    assert!(resources
        .prepare_result_writeback_governed(&inflight.receipt(), metadata(), None, effect)
        .is_err());
    let WorthQueryResourceRevalidation::Replaced(lineage) =
        resources.revalidate_with_outcome(&mut inflight).unwrap()
    else {
        panic!("expected a replacement with its Bridge lineage");
    };
    assert_ne!(
        lineage.prior_request().request_identity(),
        lineage.newer_request().request_identity(),
    );
    assert_eq!(
        resources
            .state_governed(&inflight.receipt(), metadata())
            .unwrap(),
        WorthQueryResourceState::AwaitingResult
    );
    contacts.resource.send(3, 31).unwrap();
    resources.advance(&mut inflight).unwrap();
    assert_eq!(
        resources
            .state_governed(&inflight.receipt(), metadata())
            .unwrap(),
        WorthQueryResourceState::ResultCommitted
    );
    assert_eq!(
        resources
            .with_result_governed(&inflight.receipt(), metadata(), |value| *value)
            .unwrap(),
        Some(31)
    );
    resources.close(&mut inflight).unwrap();

    drop(authority);
    drop(staged);
    drop(session);
    home.close(&execution).unwrap().reclaim();
    std::fs::remove_dir_all(directory).unwrap();
}

#[path = "writeback/fork_custody.rs"]
mod fork_custody;
#[path = "writeback/session_resources.rs"]
mod session_resources;
