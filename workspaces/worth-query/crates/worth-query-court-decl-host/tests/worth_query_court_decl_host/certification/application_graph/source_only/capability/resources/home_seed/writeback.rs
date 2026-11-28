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
    let directory = std::env::temp_dir().join(format!("worth-async-writeback-{}-{unique}", std::process::id()));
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
    let before = session.snapshot().unwrap().selected_commit().clone();
    assert!(matches!(
        authority.writeback_resource(&staged),
        BridgeAsyncWritebackCommitReport::Noop(_)
    ));
    assert_eq!(session.snapshot().unwrap().selected_commit(), &before);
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
    let preview = home.fork_preview("writeback-denied", PreviewMode::RelationalOnly).unwrap();
    let preview_session = session.clone().on_branch(preview.branch().unwrap());
    let preview_authority = preview_session.truth_writeback_authority(mutation, |_| false).unwrap();
    let preview_denial = preview_authority.writeback_resource(&staged);
    assert!(preview_denial.rejected().unwrap().detail().contains("PreviewWritebackRejected"));
    drop(preview_authority);
    drop(preview_session);
    preview.discard(&home).unwrap();
    assert_eq!(session.snapshot().unwrap().selected_commit(), &before);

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
    let rows = session.query(ReadRetention { identity: DOCUMENT_IDENTITY.to_owned() }).unwrap();
    assert_eq!(rows[0].retention_days, 23);
    let changed = session.snapshot().unwrap().selected_commit().clone();
    assert_ne!(before, changed);
    assert!(matches!(
        authority.writeback_resource(&staged),
        BridgeAsyncWritebackCommitReport::Noop(_)
    ));
    assert_eq!(session.snapshot().unwrap().selected_commit(), &changed);

    home.session(&issuer)
        .run_with_key(
            SetStatus {
                identity: "source-child".to_owned(),
                active: false,
            },
            &9001,
        )
        .unwrap();
    let revoked = session.snapshot().unwrap().selected_commit().clone();
    let denied = authority.writeback_resource(&staged);
    assert!(denied.rejected().is_some(), "{denied:?}");
    assert_eq!(session.snapshot().unwrap().selected_commit(), &revoked);

    drop(result);
    drop(staged);
    resources.close(&mut changing).unwrap();
    drop(authority);
    drop(session);
    home.close(&execution).unwrap().reclaim();
    std::fs::remove_dir_all(directory).unwrap();
}
