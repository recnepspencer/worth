//! A real stopped WAL member leaves every staged family at the same boundary.
use super::*;
use std::num::NonZeroU64;
use worth_foundational::facade::{
    AspectValue, DurableCompositeCommitIdentity, DurableCompositePublicationAttemptIdentity,
    DurableProductBranchIncarnation, ManagedCleanupObligationIdentity,
    ManagedRunObligationIdentity, OwnedAsyncObligationIdentity, ProgramSupportObligationIdentity,
    ProgramSupportStatus,
};
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_query_execution::facade::primary_graph::{
    WorthQueryManagedRunCleanupFailureKind, WorthQueryMutationCleanupFailureKind,
};
use worth_query_execution::facade::query_obligations::{
    QueryAdoptionRecord, QueryBranchAdoptionObligation, QueryConditionalDecision,
    QueryConditionalDecisionRecord, QueryConditionalPosture, QueryManagedCleanupObligation,
    QueryManagedCleanupRecord, QueryManagedRunObligation, QueryManagedRunPosture,
    QueryManagedRunRecord, QueryObligationRecord, QueryOriginalOperationData,
    QueryOriginalOperationObligation, QueryOriginalOperationPosition, QueryOriginalOperationRecord,
    QueryResourceHandoff, QueryResourceObligation, QueryResourceOriginal, QueryResourceRecord,
    QueryStoppedBranchSetObligation,
};
use worth_query_execution_lineage::facade::primary_graph::query_obligations::history::{
    QueryObligationHistory, QueryObligationJournalState,
};
use worth_query_testkit_installation::facade::installation::application_home_binding::admitted_home_roster;
use worth_relational::facade::identity::{EntityId, PartitionId};
use worth_runtime_bridge::facade::{
    BridgeOwnedAsyncDeclarationDescription, BridgeOwnedAsyncRetention,
};
use worth_runtime_world::facade::ProductBranchObservation;

pub(super) fn assert_refused_custody(
    fixture: &WorldHomeFixture,
    medium: Arc<dyn QueryObligationsMedium>,
    serving: &ServingPhysicalRuntime,
    execution: &ExecutionRequest<'_, '_>,
) {
    let bootstrap = fixture.bootstrap_root(execution);
    let observed = bootstrap.product_branch();
    let incarnation = observed.lifecycle_incarnation();
    let branch = DurableProductBranchIncarnation::from_recorded(
        incarnation.owner_identity().durable().unwrap(),
        incarnation.ordinal(),
    );
    let home = fixture.home.home_identity();
    let revision = fixture.home.binding().selected().revision();
    let successor = CanonicalDigestId::new([7; 32]);
    let history = QueryObligationHistory::installed(&admitted_home_roster());
    history.medium.set(Arc::clone(&medium)).unwrap();
    history.state().journal = Some(QueryObligationJournalState::from_ledger(
        QueryObligationLedger::empty(home),
    ));
    let driver = history.lock_publication().unwrap();
    for revision in [revision, successor] {
        driver
            .publish(
                medium.as_ref(),
                QueryProgramSupportRecord::Install { revision },
                execution,
            )
            .unwrap();
    }
    let installed_position = history.state().journal.as_ref().unwrap().ledger.position();
    let conditional = QueryConditionalDecisionRecord::Retain(QueryConditionalDecision {
        key: [3; 32],
        intent: [5; 32],
        product: branch,
        posture: QueryConditionalPosture::Retryable,
    });
    driver
        .stage(medium.as_ref(), conditional, execution)
        .unwrap();
    let original_position = installed_position + 2;
    let original = QueryOriginalOperationRecord::Retain(QueryOriginalOperationObligation {
        identity: ProgramSupportObligationIdentity::from_recorded(
            home,
            NonZeroU64::new(original_position).unwrap(),
        ),
        data: QueryOriginalOperationData {
            revision: *revision.bytes(),
            program: "court".into(),
            action: "commit".into(),
            binding: "set-balance".into(),
            branch: observed.branch_identity().name().as_str().into(),
            description: vec![1],
        },
        position: QueryOriginalOperationPosition::Initial,
    });
    driver
        .stage_scoped(medium.as_ref(), original, Some(branch), execution)
        .unwrap();
    for acquisition in
        remaining_acquisitions(observed, branch, revision, successor, original_position)
    {
        let scope = match acquisition {
            QueryObligationRecord::Adoption(_) => None,
            _ => Some(branch),
        };
        driver
            .stage_scoped(medium.as_ref(), acquisition, scope, execution)
            .unwrap();
    }
    let before = staged_families(&history);
    assert_eq!(before.len(), 7);
    let fenced = history.branch_obligations_open(observed);
    assert!(fenced);

    cancel_staged_member(serving);

    driver.settle_branch_prefix(execution).unwrap();
    let open_after_acknowledgment = history.branch_obligations_open(observed);
    assert!(!open_after_acknowledgment);
    assert_eq!(
        medium
            .read_frame(execution, installed_position + 1)
            .unwrap(),
        None
    );
    let after = staged_families(&history);
    assert!(after.is_empty());
    emit_trace(fenced, &before, open_after_acknowledgment, &after);
    driver
        .publish(
            medium.as_ref(),
            QueryProgramSupportRecord::Status {
                revision,
                before: ProgramSupportStatus::Active,
                after: ProgramSupportStatus::Retiring,
            },
            execution,
        )
        .unwrap();
    assert_eq!(
        history.state().journal.as_ref().unwrap().ledger.position(),
        installed_position + 1
    );
}

fn staged_families(history: &QueryObligationHistory) -> Vec<&'static str> {
    history
        .state()
        .journal
        .as_ref()
        .unwrap()
        .staged
        .iter()
        .map(|frame| match frame.record() {
            QueryObligationRecord::ConditionalDecision(_) => "ConditionalDecision",
            QueryObligationRecord::OriginalOperation(_) => "OriginalOperation",
            QueryObligationRecord::ManagedRun(_) => "ManagedRun",
            QueryObligationRecord::ManagedCleanup(_) => "ManagedCleanup",
            QueryObligationRecord::Resource(_) => "Resource",
            QueryObligationRecord::Adoption(QueryAdoptionRecord::RetainBranch(_)) => {
                "BranchAdoption"
            }
            QueryObligationRecord::Adoption(QueryAdoptionRecord::RetainStopped(_)) => {
                "StoppedAdoption"
            }
            other => panic!("unexpected staged record: {other:?}"),
        })
        .collect()
}

fn cancel_staged_member(serving: &ServingPhysicalRuntime) {
    let gate = serving.certification_pause_physical_mutation_at(Seam::BeforeEffectCutover);
    let cancellation = CancellationSource::new();
    let stopped =
        SerialRequest::from_memory(SerialMemoryBudget::new(None), cancellation.token(), None);
    let (view, _) = ExecutionRequest::serial(&stopped)
        .run_native_with_checkpoint(|context| context.retain_interruption_view(None))
        .unwrap();
    let view = Arc::new(view.unwrap());
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| serving.flush_staged_journal_entries(Some(view)));
        let arrived = gate.await_arrival();
        cancellation.cancel();
        gate.release();
        assert!(arrived, "the staged member must reach the physical seam");
        assert!(worker.join().unwrap(), "the stages reached their fates");
    });
}

fn remaining_acquisitions(
    observed: &ProductBranchObservation,
    branch: DurableProductBranchIncarnation,
    revision: CanonicalDigestId,
    successor: CanonicalDigestId,
    previous: u64,
) -> [QueryObligationRecord; 5] {
    let owner = branch.owner();
    let home = owner.home();
    let position = |offset| NonZeroU64::new(previous + offset).unwrap();
    let name = observed.branch_identity().name().as_str();
    let selected = observed.selected_commit().ordinal();
    let attempt = DurableCompositePublicationAttemptIdentity::from_recorded(owner, selected + 1);
    [
        QueryManagedRunRecord::Retain(QueryManagedRunObligation {
            identity: ManagedRunObligationIdentity::from_recorded(home, position(1)),
            logical_run: "bind-balance".into(),
            original_attempt: "first-attempt".into(),
            attempt: "first-attempt".into(),
            posture: QueryManagedRunPosture::Active,
            original: None,
            recovery: None,
            cold_release: None,
        })
        .into(),
        QueryManagedCleanupRecord::Retain(QueryManagedCleanupObligation {
            identity: ManagedCleanupObligationIdentity::from_recorded(home, position(2)),
            run: "bind-balance".into(),
            failure: WorthQueryMutationCleanupFailureKind::Native(
                WorthQueryManagedRunCleanupFailureKind::ProviderMemoryRetained,
            ),
            original: None,
            release: None,
            cold_release: None,
        })
        .into(),
        QueryResourceRecord::Retain(QueryResourceObligation {
            identity: OwnedAsyncObligationIdentity::from_recorded(home, position(3)),
            original: balance_resource(name, selected, revision),
            handoff: QueryResourceHandoff::default(),
            cold_release: None,
        })
        .into(),
        QueryAdoptionRecord::RetainBranch(QueryBranchAdoptionObligation {
            attempt,
            source: revision,
            target: successor,
            branch: name.into(),
            lifecycle: branch.ordinal(),
            generation: 1,
            expected: DurableCompositeCommitIdentity::from_recorded(owner, selected),
            selected_entity_count: 0,
            migration: None,
        })
        .into(),
        QueryAdoptionRecord::RetainStopped(QueryStoppedBranchSetObligation {
            attempt,
            target: successor,
            remaining: vec![(name.into(), branch.ordinal(), revision)],
            performed: Vec::new(),
            stop_diagnostic: "recovery before effect cutover".into(),
            selection_work: 1,
        })
        .into(),
    ]
}

fn balance_resource(
    branch: &str,
    commit: u64,
    revision: CanonicalDigestId,
) -> QueryResourceOriginal {
    let account = EntityId::new(PartitionId(1), 0, 0);
    QueryResourceOriginal {
        binding: "set-balance".into(),
        package: *revision.bytes(),
        schema: *revision.bytes(),
        branch: branch.into(),
        commit,
        principal: account,
        scope_subject: account,
        scope_aspect: "account".into(),
        scope_fields: vec!["balance".into()],
        scope_value: AspectValue::UInt64(0),
        query: *revision.bytes(),
        parameters: vec![],
        input: AspectValue::UInt64(1),
        declaration: BridgeOwnedAsyncDeclarationDescription {
            identity: "balance-quote".into(),
            payload_contract: 1,
            max_payload_bytes: 64,
            retry_max_attempts: 1,
            retry_delay_ticks: 1,
            timeout_ticks: 1,
            managed_queue_capacity: Some(NonZeroU64::MIN),
            retention: BridgeOwnedAsyncRetention::ProcessLocal,
            policies: None,
            keyed: None,
        },
    }
}

fn emit_trace(fenced: bool, before: &[&str], open_after_acknowledgment: bool, after: &[&str]) {
    let Some(directory) = std::env::var_os("WORTH_DST_TRACE_DIR") else {
        return;
    };
    let directory = std::path::PathBuf::from(directory);
    std::fs::create_dir_all(&directory).unwrap();
    let state = |took, fenced, staged: &[&str]| {
        serde_json::json!({
            "took": took, "fenced": fenced, "closed": false, "retained": 0, "staged": {"#set": staged}
        })
    };
    let trace = serde_json::json!({
        "#meta": {"format": "ITF"},
        "vars": ["took", "fenced", "closed", "retained", "staged"],
        "states": [
            state("Init", false, &[]),
            state("StageRefusedPrefix", fenced, before),
            state("AcknowledgeRefusedPrefix", open_after_acknowledgment, after),
        ],
    });
    std::fs::write(
        directory.join("obligation-refused-prefix.itf.json"),
        serde_json::to_vec(&trace).unwrap(),
    )
    .unwrap();
}
