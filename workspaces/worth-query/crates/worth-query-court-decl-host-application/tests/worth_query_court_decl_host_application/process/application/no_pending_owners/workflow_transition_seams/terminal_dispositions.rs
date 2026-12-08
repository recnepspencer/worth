use super::*;

pub(super) fn check_dispositions_and_close(
    home: WorthQueryApplicationHome<Schema, TargetProgram>,
    originals: &Originals,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    seam: Seam,
) {
    let rt = home.runtime().runtime();
    assert_eq!(
        read_retention(rt, rt.current_world()),
        8,
        "seam {seam:?}: authored document retention transition applied"
    );
    let (home, auth) = retain_workflow::<TargetProgram>(home);
    let input = || WorkflowReadInput {
        document_identity: DOCUMENT_IDENTITY.to_owned(),
    };
    let runtime = home.runtime().runtime();
    let scope = request_scope();
    let reviewer = authenticate_reviewer(runtime.installed_schema(), &scope);
    let basis = runtime
        .request(&reviewer, &scope)
        .retain_current_read()
        .unwrap();
    for (index, original) in originals.iter().enumerate() {
        match runtime
            .request(&reviewer, &scope)
            .at(&basis)
            .read_original_workflow::<GovernedDocumentWorkflow, SubjectRead, AuditRead>(
                home.workflow_vocabulary::<GovernedDocumentWorkflow>()
                    .unwrap(),
                original,
                input(),
                input(),
            )
            .unwrap()
        {
            WorthQueryWorkflowInstanceRead::Historical { observation, .. } => assert_eq!(
                observation.state(),
                WorthQueryWorkflowObservedState::Cancelled,
                "seam {seam:?}: original instance {index} cancelled"
            ),
            _ => panic!("seam {seam:?}: original instance {index} must be historical cancelled"),
        }
    }
    let operator = authenticate_operator(runtime.installed_schema(), &scope);
    let target = ApplicationWorkflowDefinitionReadTarget::<GovernedDocumentWorkflow>::new(
        ApplicationWorkflowDefinitionIdentity::new("reviewed-document").unwrap(),
    );
    let found = runtime
        .request(&operator, &scope)
        .at(&basis)
        .discover_workflow_definition::<GovernedDocumentWorkflow, MetadataRead>(
            home.workflow_vocabulary::<GovernedDocumentWorkflow>()
                .unwrap(),
            &target,
            input(),
        )
        .unwrap();
    assert!(
        matches!(
            found.definition(),
            WorthQueryWorkflowDefinitionDiscovery::Retired
        ),
        "seam {seam:?}: workflow definition retired"
    );
    drop((found, basis, auth));
    home.close(execution)
        .unwrap_or_else(|cause| panic!("seam {seam:?}: target home closes: {cause:?}"))
        .reclaim();
}
