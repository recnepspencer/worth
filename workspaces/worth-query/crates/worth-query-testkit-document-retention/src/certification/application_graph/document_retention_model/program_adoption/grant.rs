//! Native bootstrap issuance of the adoption grant and its real graph edges.
pub use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
pub use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationEntityKey, WorthQueryApplicationEntitySeed,
    WorthQueryApplicationRelationSeed, WorthQueryPrimaryGraphBootstrap,
};
pub fn seed(graph: &mut WorthQueryPrimaryGraphBootstrap<DocumentRetentionSchema>) {
    graph
        .bind_entity(
            WorthQueryApplicationEntitySeed::new(
                WorkflowAuthoringGrant::reference(),
                entity_key("program-adoption-grant"),
            )
            .field(
                select_field::<_, _, _, <WorkflowGrantIdentityField as RecordSelection>::Value, _, _>(WorkflowGrants, WorkflowAuthoringGrant, WorkflowAuthoringGrantFacts, "WorkflowGrantIdentityField"),
                "program-adoption-grant".to_owned().into(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(WorkflowGrants, WorkflowAuthoringGrant, WorkflowAuthoringGrantFacts, "WorkflowGrantActionField"),
                "adopt-program".to_owned(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(WorkflowGrants, WorkflowAuthoringGrant, WorkflowAuthoringGrantFacts, "WorkflowGrantPurposeField"),
                "reviewed-document".to_owned(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(WorkflowGrants, WorkflowAuthoringGrant, WorkflowAuthoringGrantFacts, "WorkflowGrantStatusField"),
                "active".to_owned(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(WorkflowGrants, WorkflowAuthoringGrant, WorkflowAuthoringGrantFacts, "WorkflowGrantWorkflowField"),
                DOCUMENT_IDENTITY.to_owned(),
            )
            .field(
                select_field::<_, _, _, u64, _, _>(WorkflowGrants, WorkflowAuthoringGrant, WorkflowAuthoringGrantFacts, "WorkflowGrantNotBeforeField"),
                0_u64,
            )
            .field(
                select_field::<_, _, _, u64, _, _>(WorkflowGrants, WorkflowAuthoringGrant, WorkflowAuthoringGrantFacts, "WorkflowGrantNotAfterField"),
                u64::MAX,
            )
            .field(
                select_field::<_, _, _, u64, _, _>(WorkflowGrants, WorkflowAuthoringGrant, WorkflowAuthoringGrantFacts, "WorkflowGrantDelegationLimitField"),
                0_u64,
            ),
        )
        .expect("workflow authoring grant must seed");
    graph
        .bind_relation(WorthQueryApplicationRelationSeed::new(
            WorkflowGrantResource::reference(),
            "program-adoption-grant-resource",
            entity_key::<WorkflowAuthoringGrant>("program-adoption-grant"),
            entity_key::<Document>("document-row-1"),
        ))
        .expect("workflow grant resource must seed");
    graph
        .bind_relation(WorthQueryApplicationRelationSeed::new(
            WorkflowGrantRelated::reference(),
            "program-adoption-grant-related",
            entity_key::<WorkflowAuthoringGrant>("program-adoption-grant"),
            entity_key::<Document>("document-row-2"),
        ))
        .expect("workflow grant related subject must seed");
    graph
        .bind_relation(WorthQueryApplicationRelationSeed::new(
            WorkflowGrantGrantor::reference(),
            "program-adoption-grant-grantor",
            entity_key::<Principal>("document-retention-operator"),
            entity_key::<WorkflowAuthoringGrant>("program-adoption-grant"),
        ))
        .expect("workflow grantor must seed");
    graph
        .bind_relation(WorthQueryApplicationRelationSeed::new(
            WorkflowGrantGrantee::reference(),
            "program-adoption-grant-grantee",
            entity_key::<Principal>("document-retention-operator"),
            entity_key::<WorkflowAuthoringGrant>("program-adoption-grant"),
        ))
        .expect("workflow grantee must seed");
}
pub fn entity_key<Entity>(
    identity: &str,
) -> WorthQueryApplicationEntityKey<DocumentRetentionSchema, Entity> {
    WorthQueryApplicationEntityKey::new(identity).unwrap()
}
