//! Shared Governed Workflow (`CorrectableRetentionBinding`) and Authored
//! Correction (`RestoreReviewedRetention`) fixture operations for C4b courts.
mod approved_workflow;
pub(super) use approved_workflow::seed_approved_workflow;

use super::{build_id, BUILD_PRIMARY};
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_query_decl::facade::application_program::{
    ApplicationWorkflowControlOutcome as Ctrl, ApplicationWorkflowDefinitionBuilder,
    ApplicationWorkflowDefinitionIdentity, ApplicationWorkflowDefinitionReadTarget,
    ApplicationWorkflowEvidenceJoinPolicy, ValidatedWorkflowDefinition,
};
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock,
    application_contribution::with_bootstrap_advancement_from_request,
    application_discovery::{
        WorthQueryWorkflowDefinitionDiscovery, WorthQueryWorkflowInstanceRead,
    },
    application_entry::{
        PublishedWorkflowInstanceRef, WorkflowApprovalDecision,
        WorkflowDefinitionExpectedPredecessor, WorkflowDefinitionPublicationOutcome,
        WorkflowInstanceStartOutcome, WorkflowProgressOutcome, WorkflowProposalOutcome,
        WorthQueryApplicationMutationOutcome as Outcome, WorthQueryApplicationRequestExt,
        WorthQueryWorkflowAssessmentDemandProgress, WorthQueryWorkflowInstanceDiscoveryIntent,
    },
    application_installation::WorthQueryApplicationProgramRoster,
    runtime::ExecutionAllocationPolicy,
    WorthQueryApplicationHome, WorthQueryApplicationHomeLocation as Location,
    WorthQueryApplicationHomeRequest,
};
use worth_query_testkit_application_oracle::facade::{
    host_interruption::opening::AdversarialPlacement, host_observation,
};
use worth_query_testkit_document_retention::facade::document_retention_model::{
    actor_generation::validated_actor_program,
    assessment_output::RetentionAssessmentDemand,
    correctable_retention::{CorrectableRetentionBinding, CorrectableRetentionIntent},
    host::{host_limits, seed_host},
    model_lifecycle::validated_model_lifecycle_program,
    operator_identity::{authenticate_operator, authenticate_reviewer, request_scope},
    programs::{
        validated_first_program, validated_removed_operation_program, validated_second_program,
        RetentionProgramP0,
    },
    retention_entry::{DocumentRetentionWritten, SetRetentionDenial, DOCUMENT_IDENTITY},
    schema::{DocumentRetentionQuery, DocumentRetentionSchema as Schema, SetRetentionInput},
    workflow::{
        authoring_intent, definition_limits,
        governed_read::{
            AuditRead, GovernedDocumentWorkflow, MetadataRead, SubjectRead, WorkflowReadInput,
        },
        install_certification_authentication,
        runtime::{install_workflow_spec_for, workflow_resources},
        CertificationAuthenticationOwner, WorkflowAdvanceInput, WorkflowAdvanceIntent,
        WorkflowApprovalCapability, WorkflowApprovalIntent, WorkflowDefinitionAuthoringBinding,
        WorkflowInstanceStartInput, WorkflowInstanceStartIntent,
    },
};

pub(super) type WorkflowHome = WorthQueryApplicationHome<Schema, RetentionProgramP0>;

const DEF_NAME: &str = "reviewed-document";
const KEY_PUB: u64 = 5001;
const KEY_START: u64 = 5002;
const KEY_PROPOSE: u64 = 5003;
const KEY_JOIN: u64 = 5008;
const KEY_ADV_APPROVAL: u64 = 5009;
const KEY_APPROVE: u64 = 5010;
const KEY_ADV_APPLY: u64 = 5011;
const KEY_APPLY: u64 = 5012;
pub(super) const UPDATED_RETENTION: u64 = 8;

pub(super) fn wf_input() -> WorkflowReadInput {
    WorkflowReadInput {
        document_identity: DOCUMENT_IDENTITY.to_owned(),
    }
}
fn adv_intent() -> WorkflowAdvanceIntent {
    WorkflowAdvanceIntent {
        input: WorkflowAdvanceInput {
            document_identity: DOCUMENT_IDENTITY.to_owned(),
        },
    }
}

pub(super) fn open_workflow_home(
    location: &Location,
    placement: Option<AdversarialPlacement>,
    execution: ExecutionRequest<'_, '_>,
) -> (WorkflowHome, CertificationAuthenticationOwner) {
    let owned_location = match location {
        Location::MemoryOnly => Location::MemoryOnly,
        Location::Directory(path) => Location::Directory(path.clone()),
    };
    let mut req = WorthQueryApplicationHomeRequest::new(
        owned_location,
        validated_first_program(),
        WorthQueryApplicationProgramRoster::new()
            .support(validated_second_program())
            .support(validated_removed_operation_program())
            .support(validated_actor_program())
            .support(validated_model_lifecycle_program()),
        Schema::declaration().unwrap(),
        ((),),
        build_id(BUILD_PRIMARY),
        host_limits(WorthQueryAdmissionClock::system()),
        seed_host,
    );
    if let Some(p) = placement {
        req = host_observation::opening::attach_placement(req, p).0;
    }
    let home = *with_bootstrap_advancement_from_request(execution, |phase| {
        Box::new(req.open_in_advancement(&phase).unwrap())
    })
    .unwrap();
    let spec = install_workflow_spec_for::<RetentionProgramP0, GovernedDocumentWorkflow>(
        home.runtime().installed_schema(),
        home.runtime().installed_program(),
        workflow_resources(),
    );
    let auth = install_certification_authentication(home.runtime().installed_schema());
    (
        home.retain_workflow_spec(spec, auth.signing_owner())
            .unwrap(),
        auth,
    )
}

fn correctable_workflow_def() -> ValidatedWorkflowDefinition<GovernedDocumentWorkflow> {
    let mut b = ApplicationWorkflowDefinitionBuilder::<GovernedDocumentWorkflow>::new(
        DEF_NAME,
        definition_limits(),
    )
    .unwrap();
    let propose = b
        .operation_binding::<WorkflowDefinitionAuthoringBinding>("propose")
        .unwrap();
    let s1 = b
        .assessment::<DocumentRetentionQuery>("checks/structural")
        .unwrap();
    let s2 = b
        .assessment::<DocumentRetentionQuery>("checks/compliance")
        .unwrap();
    let ev = b
        .evidence_join(
            "checks/evidence",
            ApplicationWorkflowEvidenceJoinPolicy::AllRequiredPassing,
        )
        .unwrap();
    let approval = b
        .approval::<WorkflowApprovalCapability>("approval")
        .unwrap();
    let apply = b
        .operation_binding::<CorrectableRetentionBinding>("apply")
        .unwrap();
    let (done, rej) = (
        b.terminal("applied").unwrap(),
        b.terminal("rejected").unwrap(),
    );
    b.start(&propose)
        .control(&propose, Ctrl::Completed, &s1)
        .control(&s1, Ctrl::Completed, &s2)
        .control(&s2, Ctrl::Completed, &ev)
        .control(&ev, Ctrl::EvidenceSatisfied, &approval)
        .control(&ev, Ctrl::EvidenceFailed, &rej)
        .control(&approval, Ctrl::Approved, &apply)
        .control(&approval, Ctrl::Rejected, &rej)
        .control(&apply, Ctrl::Completed, &done)
        .proposal_for_assessment(&propose, &s1)
        .proposal_for_assessment(&propose, &s2)
        .assessment_evidence(&s1, &ev)
        .assessment_evidence(&s2, &ev)
        .proposal_for_approval(&propose, &approval)
        .joined_evidence(&ev, &approval)
        .approval_authority(&approval, &apply)
        .operation_input(&propose, &apply);
    b.finish().unwrap().validate().unwrap()
}

pub(super) fn advance(
    home: &WorkflowHome,
    instance: PublishedWorkflowInstanceRef,
    key: u64,
) -> WorkflowProgressOutcome {
    let runtime = home.runtime().runtime();
    let scope = request_scope();
    let operator = authenticate_operator(runtime.installed_schema(), &scope);
    runtime
        .request(&operator, &scope)
        .on_branch(instance.branch())
        .mutate(adv_intent())
        .without_source()
        .idempotency(&key)
        .prepare_workflow_advance(
            home.workflow_vocabulary::<GovernedDocumentWorkflow>()
                .unwrap(),
            instance,
        )
        .unwrap()
        .execute()
}

fn run_assessment(
    home: &WorkflowHome,
    instance: PublishedWorkflowInstanceRef,
    assess_key: u64,
    accept_key: u64,
) {
    let runtime = home.runtime().runtime();
    let mut owner = {
        let scope = request_scope();
        let operator = authenticate_operator(runtime.installed_schema(), &scope);
        runtime
            .request(&operator, &scope)
            .on_branch(instance.branch())
            .mutate(adv_intent())
            .without_source()
            .idempotency(&assess_key)
            .prepare_workflow_advance(
                home.workflow_vocabulary::<GovernedDocumentWorkflow>()
                    .unwrap(),
                instance.clone(),
            )
            .unwrap()
            .into_assessment_demand(RetentionAssessmentDemand::new(DOCUMENT_IDENTITY))
            .unwrap()
            .retain_operation(home.runtime())
            .unwrap()
    };
    let settlement = loop {
        let scope = request_scope();
        let operator = authenticate_operator(runtime.installed_schema(), &scope);
        let req = runtime
            .request(&operator, &scope)
            .on_branch(instance.branch());
        match owner.advance(&req).unwrap() {
            WorthQueryWorkflowAssessmentDemandProgress::Settled(settled) => break settled,
            WorthQueryWorkflowAssessmentDemandProgress::Progressed => continue,
            WorthQueryWorkflowAssessmentDemandProgress::Pending => panic!("assessment blocked"),
        }
    };
    let scope = request_scope();
    let operator = authenticate_operator(runtime.installed_schema(), &scope);
    let outcome = runtime
        .request(&operator, &scope)
        .on_branch(instance.branch())
        .mutate(adv_intent())
        .without_source()
        .idempotency(&accept_key)
        .prepare_workflow_advance(
            home.workflow_vocabulary::<GovernedDocumentWorkflow>()
                .unwrap(),
            instance,
        )
        .unwrap()
        .accept_assessment(&settlement)
        .unwrap();
    assert!(matches!(outcome, WorkflowProgressOutcome::Completed(_)));
}

pub(super) fn discover_original_start(
    home: &WorkflowHome,
) -> WorthQueryWorkflowInstanceDiscoveryIntent<Schema> {
    let runtime = home.runtime().runtime();
    let scope = request_scope();
    let operator = authenticate_operator(runtime.installed_schema(), &scope);
    let req = runtime.request(&operator, &scope);
    let basis = req.retain_current_read().unwrap();
    let target = ApplicationWorkflowDefinitionReadTarget::<GovernedDocumentWorkflow>::new(
        ApplicationWorkflowDefinitionIdentity::new(DEF_NAME).unwrap(),
    );
    let found = req
        .at(&basis)
        .discover_workflow_definition::<GovernedDocumentWorkflow, MetadataRead>(
            home.workflow_vocabulary::<GovernedDocumentWorkflow>()
                .unwrap(),
            &target,
            wf_input(),
        )
        .unwrap();
    let WorthQueryWorkflowDefinitionDiscovery::Current(def) = found.definition() else {
        panic!("published definition must be current");
    };
    runtime
        .request(&operator, &scope)
        .mutate(WorkflowInstanceStartIntent {
            input: WorkflowInstanceStartInput {
                document_identity: DOCUMENT_IDENTITY.to_owned(),
            },
        })
        .without_source()
        .idempotency(&KEY_START)
        .prepare_workflow_instance_start(
            home.workflow_vocabulary::<GovernedDocumentWorkflow>()
                .unwrap(),
            def.clone(),
        )
        .unwrap()
        .discovery_intent()
}

pub(super) fn run_correctable_step(
    home: &WorkflowHome,
    original: &WorthQueryWorkflowInstanceDiscoveryIntent<Schema>,
) -> Outcome<SetRetentionDenial, DocumentRetentionWritten> {
    let runtime = home.runtime().runtime();
    let scope = request_scope();
    let reviewer = authenticate_reviewer(runtime.installed_schema(), &scope);
    let operator = authenticate_operator(runtime.installed_schema(), &scope);
    let basis = runtime
        .request(&reviewer, &scope)
        .retain_current_read()
        .unwrap();
    let WorthQueryWorkflowInstanceRead::Live { instance, .. } = runtime
        .request(&reviewer, &scope)
        .at(&basis)
        .read_original_workflow::<GovernedDocumentWorkflow, SubjectRead, AuditRead>(
            home.workflow_vocabulary::<GovernedDocumentWorkflow>()
                .unwrap(),
            original,
            wf_input(),
            wf_input(),
        )
        .unwrap()
    else {
        panic!("workflow instance must remain live before completion");
    };
    drop(basis);
    let WorkflowProgressOutcome::AwaitingOperation(required) =
        advance(home, instance.clone(), KEY_ADV_APPLY)
    else {
        panic!("approved workflow must await CorrectableRetention")
    };
    runtime
        .request(&operator, &scope)
        .on_branch(instance.branch())
        .mutate(CorrectableRetentionIntent {
            input: SetRetentionInput {
                identity: DOCUMENT_IDENTITY.to_owned(),
                retention_days: UPDATED_RETENTION,
            },
        })
        .without_source()
        .idempotency(&KEY_APPLY)
        .for_workflow_operation(
            home.workflow_vocabulary::<GovernedDocumentWorkflow>()
                .unwrap(),
            &required,
        )
        .unwrap()
        .advanced()
        .execute_in_program(home.runtime(), ExecutionAllocationPolicy::SystemAllocation)
        .unwrap()
}
