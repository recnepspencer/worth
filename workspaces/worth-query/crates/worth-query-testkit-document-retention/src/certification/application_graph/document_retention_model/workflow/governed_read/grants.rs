//! Independently issued read grants use the actual existing native capability contract.
pub use super::super::super::retention_entry::DOCUMENT_IDENTITY;
pub use super::super::declaration::*;
pub use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
pub use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationEntityKey, WorthQueryApplicationEntitySeed,
    WorthQueryApplicationRelationSeed, WorthQueryPrimaryGraphBootstrap,
};
pub fn seed(graph: &mut WorthQueryPrimaryGraphBootstrap<DocumentRetentionSchema>) {
    for (grant, action, grantees) in [
        (
            "workflow-subject-read-grant",
            SubjectReadCapability::ACTION,
            &["document-retention-operator", "document-retention-reviewer"][..],
        ),
        (
            "workflow-definition-read-grant",
            DefinitionReadCapability::ACTION,
            &["document-retention-operator"][..],
        ),
        (
            "workflow-metadata-read-grant",
            MetadataReadCapability::ACTION,
            &["document-retention-operator"][..],
        ),
        (
            "workflow-audit-read-grant",
            AuditReadCapability::ACTION,
            &["document-retention-reviewer"][..],
        ),
    ] {
        seed_grant(
            graph,
            grant,
            action,
            "document-row-1",
            DOCUMENT_IDENTITY,
            grantees,
        );
    }
    // The installed start capability also requires this principal-to-resource allow path.
    // Its exact start grant below remains separate from Subject/Definition/Audit grants.
    graph
        .bind_relation(WorthQueryApplicationRelationSeed::new(
            WorkflowDocumentOwner::reference(),
            "workflow-second-document-owner",
            key::<Principal>("document-retention-operator"),
            key::<Document>("document-row-2"),
        ))
        .expect("second-subject start has its genuine owner path");
    // Genuine second-subject start authority; it does not grant second-subject Subject read.
    seed_grant(
        graph,
        "workflow-second-subject-start",
        "start-workflow-instance",
        "document-row-2",
        super::super::super::retention_entry::RELATED_DOCUMENT_IDENTITY,
        &["document-retention-operator"],
    );
    // A second independently authorized definition-read scope makes continuation
    // scope substitution observable even though both fresh capabilities admit.
    seed_grant(
        graph,
        "workflow-second-definition-read",
        DefinitionReadCapability::ACTION,
        "document-row-2",
        super::super::super::retention_entry::RELATED_DOCUMENT_IDENTITY,
        &["document-retention-operator"],
    );
}
pub fn seed_grant(
    graph: &mut WorthQueryPrimaryGraphBootstrap<DocumentRetentionSchema>,
    grant: &str,
    action: &str,
    document: &str,
    identity: &str,
    grantees: &[&str],
) {
    graph
        .bind_entity(
            WorthQueryApplicationEntitySeed::new(WorkflowAuthoringGrant::reference(), key(grant))
                .field(
                    select_field::<
                        _,
                        _,
                        _,
                        <WorkflowGrantIdentityField as RecordSelection>::Value,
                        _,
                        _,
                    >(
                        WorkflowGrants,
                        WorkflowAuthoringGrant,
                        WorkflowAuthoringGrantFacts,
                        "WorkflowGrantIdentityField",
                    ),
                    grant.to_owned().into(),
                )
                .field(
                    select_field::<_, _, _, String, _, _>(
                        WorkflowGrants,
                        WorkflowAuthoringGrant,
                        WorkflowAuthoringGrantFacts,
                        "WorkflowGrantActionField",
                    ),
                    action.to_owned(),
                )
                .field(
                    select_field::<_, _, _, String, _, _>(
                        WorkflowGrants,
                        WorkflowAuthoringGrant,
                        WorkflowAuthoringGrantFacts,
                        "WorkflowGrantPurposeField",
                    ),
                    "reviewed-document".to_owned(),
                )
                .field(
                    select_field::<_, _, _, String, _, _>(
                        WorkflowGrants,
                        WorkflowAuthoringGrant,
                        WorkflowAuthoringGrantFacts,
                        "WorkflowGrantStatusField",
                    ),
                    "active".to_owned(),
                )
                .field(
                    select_field::<_, _, _, String, _, _>(
                        WorkflowGrants,
                        WorkflowAuthoringGrant,
                        WorkflowAuthoringGrantFacts,
                        "WorkflowGrantWorkflowField",
                    ),
                    identity.to_owned(),
                )
                .field(
                    select_field::<_, _, _, u64, _, _>(
                        WorkflowGrants,
                        WorkflowAuthoringGrant,
                        WorkflowAuthoringGrantFacts,
                        "WorkflowGrantNotBeforeField",
                    ),
                    0_u64,
                )
                .field(
                    select_field::<_, _, _, u64, _, _>(
                        WorkflowGrants,
                        WorkflowAuthoringGrant,
                        WorkflowAuthoringGrantFacts,
                        "WorkflowGrantNotAfterField",
                    ),
                    u64::MAX,
                )
                .field(
                    select_field::<_, _, _, u64, _, _>(
                        WorkflowGrants,
                        WorkflowAuthoringGrant,
                        WorkflowAuthoringGrantFacts,
                        "WorkflowGrantDelegationLimitField",
                    ),
                    0_u64,
                ),
        )
        .expect("independent read grant seeds");
    graph
        .bind_relation(WorthQueryApplicationRelationSeed::new(
            WorkflowGrantResource::reference(),
            format!("{grant}-resource"),
            key::<WorkflowAuthoringGrant>(grant),
            key::<Document>(document),
        ))
        .unwrap();
    graph
        .bind_relation(WorthQueryApplicationRelationSeed::new(
            WorkflowGrantGrantor::reference(),
            format!("{grant}-issuer"),
            key::<Principal>("document-retention-operator"),
            key::<WorkflowAuthoringGrant>(grant),
        ))
        .unwrap();
    for grantee in grantees {
        graph
            .bind_relation(WorthQueryApplicationRelationSeed::new(
                WorkflowGrantGrantee::reference(),
                format!("{grant}-{grantee}"),
                key::<Principal>(grantee),
                key::<WorkflowAuthoringGrant>(grant),
            ))
            .unwrap();
    }
}
pub fn key<E>(text: &str) -> WorthQueryApplicationEntityKey<DocumentRetentionSchema, E> {
    WorthQueryApplicationEntityKey::new(text).unwrap()
}
