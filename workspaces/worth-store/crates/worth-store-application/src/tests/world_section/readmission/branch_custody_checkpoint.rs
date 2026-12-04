//! Audit churn does not enlarge the selected branch custody snapshot.
use super::*;
use crate::{HomeBranchAudit, HomeCustodyPrincipal};
use worth_execution::{CancellationToken, SerialMemoryBudget, SerialRequest};

#[test]
fn a_checkpointed_audit_prefix_does_not_enlarge_the_branch_custody_snapshot() {
    let directory = tempfile::tempdir().unwrap();
    let policy = SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(64 << 20)),
        CancellationToken::new(),
        None,
    );
    let request = &ExecutionRequest::serial(&policy);
    let home = open_attached_home(&directory, request);
    let custody = home.branch_custody();
    custody.readmit(request).unwrap();
    let size = |home: &WorldReadmittedApplicationHome<(), (), (), (), ()>| {
        crate::checkpoint::read_with_anchor_generation(&home.home.context.serving, request)
            .unwrap()
            .0
            .unwrap()
            .branch_custody()
            .len()
    };
    let append = |custody: &crate::HomeBranchCustody, ordinal: usize| {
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
    append(&custody, 0);
    home.checkpoint(request).unwrap();
    let before = size(&home);
    for ordinal in 1..80 {
        append(&custody, ordinal);
    }
    home.checkpoint(request).unwrap();
    assert_eq!(size(&home), before);
    drop(custody);
    home.close(request)
        .unwrap_or_else(|cause| panic!("close: {:?}", cause.reason()));

    let reopened = open_attached_home(&directory, request);
    let custody = reopened.branch_custody();
    custody.readmit(request).unwrap();
    append(&custody, 80);
    let page = custody.audit_after(request, 78, 3).unwrap();
    assert_eq!(
        page.iter()
            .map(|row| row.revision.unwrap())
            .collect::<Vec<_>>(),
        [78, 79, 80]
    );
}
