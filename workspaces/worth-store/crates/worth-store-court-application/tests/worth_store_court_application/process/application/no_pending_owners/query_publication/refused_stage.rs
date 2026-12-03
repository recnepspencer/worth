//! A real stopped WAL member leaves every staged family at the same boundary.
use super::*;
use std::num::NonZeroU64;
use worth_foundational::facade::{
    DurableProductBranchIncarnation, ProgramSupportObligationIdentity, ProgramSupportStatus,
};
use worth_query_execution::facade::query_obligations::{
    QueryConditionalDecision, QueryConditionalDecisionRecord, QueryConditionalPosture,
    QueryOriginalOperationData, QueryOriginalOperationObligation, QueryOriginalOperationPosition,
    QueryOriginalOperationRecord,
};

pub(super) fn assert_refused_custody(
    fixture: &WorldHomeFixture,
    medium: &dyn QueryObligationsMedium,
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
    let mut admitted = QueryObligationLedger::empty(home);
    let mut generations = QueryObligationPublicationGenerations::from_journal(&admitted);
    let installed = admitted
        .prepare(
            QueryProgramSupportRecord::Install { revision },
            &mut generations,
        )
        .unwrap();
    assert!(matches!(
        drive(medium, &installed, execution),
        Outcome::Committed(_)
    ));
    admitted.readmit(installed).unwrap();
    let mut plan = admitted.clone();

    let conditional = plan
        .prepare(
            QueryConditionalDecisionRecord::Retain(QueryConditionalDecision {
                key: [3; 32],
                intent: [5; 32],
                product: branch,
                posture: QueryConditionalPosture::Retryable,
            }),
            &mut generations,
        )
        .unwrap();
    plan.readmit(conditional.clone()).unwrap();
    let original = plan
        .prepare_scoped(
            QueryOriginalOperationRecord::Retain(QueryOriginalOperationObligation {
                identity: ProgramSupportObligationIdentity::from_recorded(
                    home,
                    NonZeroU64::new(conditional.position() + 1).unwrap(),
                ),
                data: QueryOriginalOperationData {
                    revision: *revision.bytes(),
                    program: "court".to_owned(),
                    action: "commit".to_owned(),
                    binding: "set-balance".to_owned(),
                    branch: observed.branch_identity().name().as_str().to_owned(),
                    description: vec![1],
                },
                position: QueryOriginalOperationPosition::Initial,
            })
            .into(),
            Some(branch),
            &mut generations,
        )
        .unwrap();
    drop(bootstrap);
    let staged = [conditional, original];
    for frame in &staged {
        assert!(matches!(
            medium.stage_publication(execution, frame),
            Outcome::Staged
        ));
    }
    let fenced = admitted.has_open_branch_obligations(branch, None, &staged, |_| false);
    assert!(fenced);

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

    for frame in &staged {
        let Outcome::ProvenNoEffect(proof) = drive(medium, frame, execution) else {
            panic!(
                "the actual physical refusal belongs to frame {}",
                frame.position()
            );
        };
        assert_eq!(proof.subject().position(), frame.position());
        assert_eq!(proof.subject().payload_digest(), frame.payload_digest());
        medium.acknowledge_no_effect(proof).unwrap();
    }
    assert_eq!(
        medium
            .read_frame(execution, admitted.position() + 1)
            .unwrap(),
        None
    );
    let open_after_acknowledgment =
        admitted.has_open_branch_obligations(branch, None, &[], |_| false);
    assert!(!open_after_acknowledgment);
    emit_trace(fenced, open_after_acknowledgment);
    let fresh = admitted
        .prepare(
            QueryProgramSupportRecord::Status {
                revision,
                before: ProgramSupportStatus::Active,
                after: ProgramSupportStatus::Retiring,
            },
            &mut generations,
        )
        .unwrap();
    assert!(matches!(
        drive(medium, &fresh, execution),
        Outcome::Committed(_)
    ));
}

fn emit_trace(fenced: bool, open_after_acknowledgment: bool) {
    let Some(directory) = std::env::var_os("WORTH_DST_TRACE_DIR") else {
        return;
    };
    let directory = std::path::PathBuf::from(directory);
    std::fs::create_dir_all(&directory).unwrap();
    let state = |took, fenced| serde_json::json!({ "took": took, "fenced": fenced, "closed": false, "retained": 0 });
    let trace = serde_json::json!({
        "#meta": {"format": "ITF"},
        "vars": ["took", "fenced", "closed", "retained"],
        "states": [
            state("Init", false),
            state("StageRefusedPrefix", fenced),
            state("AcknowledgeRefusedPrefix", open_after_acknowledgment),
        ],
    });
    std::fs::write(
        directory.join("obligation-refused-prefix.itf.json"),
        serde_json::to_vec(&trace).unwrap(),
    )
    .unwrap();
}
