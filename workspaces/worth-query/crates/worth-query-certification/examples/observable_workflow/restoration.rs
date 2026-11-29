//! Graceful Directory reopen reacquires descriptive history with fresh disclosure.
use crate::{
    definition::MixedWorkflow,
    document_retention_model::{
        operator_identity::{
            authenticate_operator, authenticate_reviewer, authenticate_ungranted_reviewer,
            request_scope,
        },
        retention_entry::DOCUMENT_IDENTITY,
        schema::DocumentRetentionSchema,
        workflow::governed_read::{AuditRead, SubjectRead, WorkflowReadInput},
    },
};
use std::path::{Path, PathBuf};
use worth_query_decl::facade::application_program::ApplicationWorkflowControlOutcome;
use worth_query_host::facade::{application_discovery::*, application_entry::*};

/// Only the Home location, non-authoritative intent and plain oracles cross close.
pub struct CapturedJourney {
    pub home_directory: PathBuf,
    pub original_start: WorthQueryWorkflowInstanceDiscoveryIntent<DocumentRetentionSchema>,
    pub expected_start: [u64; 3],
    pub expected_proposer: [u64; 3],
    pub expected_approver: [u64; 3],
    pub proposal_identity: String,
    pub directory: PathBuf,
}

pub fn inspect(captured: CapturedJourney, expected_state: WorthQueryWorkflowObservedState) {
    let application = crate::document_retention_model::installation::open(
        &captured.home_directory,
        crate::resource_monitor::Configuration::default(),
    );
    inspect_reopened(&application, captured, expected_state);
    crate::document_retention_model::installation::close(application);
}

// Do not merge the request/audit temporaries into the native reopen call frame.
#[inline(never)]
fn inspect_reopened(
    application: &crate::document_retention_model::MixedApplication,
    captured: CapturedJourney,
    expected_state: WorthQueryWorkflowObservedState,
) {
    let CapturedJourney {
        home_directory: _,
        original_start,
        expected_start,
        expected_proposer,
        expected_approver,
        proposal_identity,
        directory,
    } = captured;
    // No transport/verifier is installed here: reading cannot dispatch the archive again.
    let runtime = application.runtime();
    let scope = request_scope();
    let operator = authenticate_operator(runtime.installed_schema(), &scope);
    let reviewer = authenticate_reviewer(runtime.installed_schema(), &scope);
    let unauthorized = authenticate_ungranted_reviewer(runtime.installed_schema(), &scope);
    let request = runtime.request(&operator, &scope);
    let basis = request
        .retain_current_read()
        .expect("retain one exact reopened data basis");
    let discovered = request
        .at(&basis)
        .read_original_workflow::<MixedWorkflow, SubjectRead, AuditRead>(
            application.vocabulary(),
            &original_start,
            input(),
            input(),
        )
        .expect("fresh reopened subject admission must disclose the original start");
    let observation = match discovered {
        WorthQueryWorkflowInstanceRead::Historical {
            posture: WorthQueryWorkflowHistoricalPosture::Ended,
            observation,
        } => observation,
        WorthQueryWorkflowInstanceRead::Historical { .. } => {
            panic!("the original main occurrence must be Ended")
        }
        WorthQueryWorkflowInstanceRead::Live { .. } => {
            panic!("ended original workflow cannot become executable after reopen")
        }
        WorthQueryWorkflowInstanceRead::Missing { .. } => {
            panic!("current reopen must retain the performed original start")
        }
    };
    assert_eq!(observation.state(), expected_state);
    assert_eq!(observation.selected_commit(), basis.selected_commit());
    assert!(observation
        .recorded_paths()
        .iter()
        .any(|path| path == "archive-completion"));
    assert!(matches!(
        observation.audit(),
        WorthQueryWorkflowAudit::Withheld
    ));
    let audited = runtime
        .request(&reviewer, &scope)
        .at(&basis)
        .read_original_workflow::<MixedWorkflow, SubjectRead, AuditRead>(
            application.vocabulary(),
            &original_start,
            input(),
            input(),
        )
        .expect("reopened audit requires its own freshly admitted reviewer");
    let WorthQueryWorkflowInstanceRead::Historical {
        posture: WorthQueryWorkflowHistoricalPosture::Ended,
        observation: audit,
    } = audited
    else {
        panic!("independent audit cannot change the original ended posture");
    };
    assert_eq!(audit.selected_commit(), basis.selected_commit());
    match audit.audit() {
        WorthQueryWorkflowAudit::Visible {
            start,
            end: Some(end),
            ..
        } => {
            assert_eq!(actor(start), expected_start);
            match end {
                WorkflowEndingActorProvenance::Principal(principal) => assert_eq!(
                    [
                        u64::from(principal.partition_id.0),
                        principal.local_slot.0,
                        u64::from(principal.generation.0)
                    ],
                    expected_start,
                ),
                WorkflowEndingActorProvenance::HomeWorldOwner(_) => {
                    panic!("the actual completing actor was the admitted operator")
                }
            }
        }
        _ => panic!("reopened audit must retain genuine start and terminal advancer"),
    }
    let page = crate::history::page(application, &reviewer, &scope, &basis, audit.target());
    let withheld =
        crate::history::page(application, &operator, &scope, &basis, observation.target());
    assert_eq!(page.basis().selected_commit(), basis.selected_commit());
    assert_eq!(page.entries().len(), withheld.entries().len());
    for (entry, hidden) in page.entries().iter().zip(withheld.entries()) {
        assert_eq!(entry.occurrence(), hidden.occurrence());
        assert_eq!(entry.node_path(), hidden.node_path());
        assert_eq!(entry.outcome(), hidden.outcome());
        assert!(matches!(
            hidden.audit(),
            WorthQueryWorkflowHistoryAudit::Withheld
        ));
    }
    if expected_state == WorthQueryWorkflowObservedState::DeadlineElapsed {
        let last = page.entries().last().expect("the persisted timeout transition");
        assert_eq!(last.node_path(), "archive-completion");
        assert_eq!(last.outcome(), ApplicationWorkflowControlOutcome::TimedOut);
    }
    let proposed = page
        .entries()
        .iter()
        .find(|entry| entry.proposal().is_some())
        .expect("original proposal survives reopen");
    assert_eq!(proposed.proposal().unwrap().identity(), proposal_identity);
    match proposed.audit() {
        WorthQueryWorkflowHistoryAudit::Visible {
            proposer: Some(proposer),
            ..
        } => assert_eq!(actor(proposer), expected_proposer),
        _ => panic!("reopen must retain the original admitted proposer"),
    }
    let approved = page
        .entries()
        .iter()
        .find(|entry| entry.approval().is_some())
        .expect("original approval survives reopen");
    assert_eq!(
        approved.approval().unwrap().proposal_identity(),
        proposal_identity
    );
    match approved.audit() {
        WorthQueryWorkflowHistoryAudit::Visible {
            approver: Some(approver),
            ..
        } => assert_eq!(actor(approver), expected_approver),
        _ => panic!("reopen must retain the distinct admitted approver"),
    }
    assert_ne!(expected_proposer, expected_approver);
    let denied = runtime
        .request(&unauthorized, &scope)
        .at(&basis)
        .read_original_workflow::<MixedWorkflow, SubjectRead, AuditRead>(
            application.vocabulary(),
            &original_start,
            input(),
            input(),
        );
    assert!(
        matches!(
            denied,
            Err(WorthQueryWorkflowObservationDenial::Read(
                WorthQueryWorkflowReadDenial::Authorization(_)
            ))
        ),
        "missing disclosure permission must remain a denial, not a missing workflow"
    );
    assert_eq!(
        request.retain_current_read().unwrap().selected_commit(),
        basis.selected_commit(),
        "read-only reopening inspection must not publish"
    );
    assert_archive(&directory);
    println!("reopened the original workflow ({expected_state:?}) and independent audit without repeating its archive: {}", directory.display());
}

pub fn assert_archive(directory: &Path) {
    let mut artifacts = std::fs::read_dir(directory).expect("read the real archive directory");
    let artifact = artifacts.next().expect("one archive artifact").unwrap();
    assert!(
        artifacts.next().is_none(),
        "only the original archival effect exists"
    );
    assert_eq!(
        std::fs::read(artifact.path()).unwrap(),
        format!("{DOCUMENT_IDENTITY}\n9\n").into_bytes()
    );
}
fn actor(value: &WorthQueryWorkflowRecordedActor) -> [u64; 3] {
    let id = value.entity_id();
    [
        id.partition_value_u64(),
        id.local_slot_value(),
        u64::from(id.generation_value()),
    ]
}
fn input() -> WorkflowReadInput {
    WorkflowReadInput {
        document_identity: DOCUMENT_IDENTITY.to_owned(),
    }
}
