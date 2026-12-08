//! Audit churn does not enlarge the selected branch custody snapshot.
use super::{open, DirectoryHome};
use worth_execution::{CancellationToken, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_query_host::facade::{HomeBranchAudit, HomeCustodyPrincipal};
use worth_store_application::{ApplicationHomeCloseOutcome, QueryJournalStreamId};

#[test]
fn a_checkpointed_audit_prefix_does_not_enlarge_the_branch_custody_snapshot() {
    let directory = tempfile::tempdir().unwrap();
    let policy = SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(64 << 20)),
        CancellationToken::new(),
        None,
    );
    let request = &ExecutionRequest::serial(&policy);
    let size = |home: &DirectoryHome| {
        home.query_journal(QueryJournalStreamId::BranchCustody)
            .with_selected_checkpoint(request, |section| section.unwrap().len())
            .unwrap()
    };
    let append = |journals: &worth_query_host::facade::HomeBranchJournals, ordinal: usize| {
        let custody = journals.branch_custody();
        custody
            .record_audit(
                request,
                HomeBranchAudit {
                    principal: HomeCustodyPrincipal::new("court".to_owned(), "operator".to_owned()),
                    operation: "tag".to_owned(),
                    branch: format!("frontier-{ordinal:03}"),
                    revision: Some(ordinal as u64),
                    refusal: None,
                },
            )
            .unwrap();
    };
    let checkpoint = |home: DirectoryHome| {
        home.checkpoint(request).unwrap();
        assert!(matches!(
            home.close(request)
                .unwrap_or_else(|cause| panic!("close: {:?}", cause.reason())),
            ApplicationHomeCloseOutcome::Closed { .. }
        ));
    };
    let (home, journals) = open(directory.path(), request);
    journals.forks().readmit(request).unwrap();
    journals.branch_custody().readmit(request).unwrap();
    append(&journals, 0);
    checkpoint(home);

    let (home, journals) = open(directory.path(), request);
    let before = size(&home);
    journals.forks().readmit(request).unwrap();
    journals.branch_custody().readmit(request).unwrap();
    for ordinal in 1..80 {
        append(&journals, ordinal);
    }
    checkpoint(home);

    let (reopened, journals) = open(directory.path(), request);
    assert_eq!(size(&reopened), before);
    journals.forks().readmit(request).unwrap();
    let custody = journals.branch_custody();
    custody.readmit(request).unwrap();
    let journal = reopened.query_journal(QueryJournalStreamId::BranchCustody);
    assert!(matches!(
        journal.with_selected_checkpoint(request, |_| ()),
        Err(worth_store_application::ApplicationHomeCheckpointDenial::WorldSectionRequired)
    ));
    append(&journals, 80);
    let page = custody.audit_after(request, 78, 3).unwrap();
    assert_eq!(
        page.iter()
            .map(|row| row.revision.unwrap())
            .collect::<Vec<_>>(),
        [78, 79, 80]
    );
}
