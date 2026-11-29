use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
pub use worth_query_decl::facade::{
    worth_query_capability, worth_query_capability_context, worth_query_capability_provenance,
    worth_query_operation_reads,
};
pub use worth_query_host::facade::declaration::application_capability::{
    ApplicationCapabilityEntitySelector, ApplicationCapabilityRelatedEntitySelector,
    ApplicationCapabilityRequest, ApplicationCapabilityRequestContext,
    ApplicationCapabilityRequestProjection, ApplicationCapabilityRequestProjectionDenial,
};
pub use worth_query_host::facade::declaration::application_schema::{
    ApplicationEncodedScalarValue, ApplicationSchemaDeclarationBuilder,
    StringApplicationValueBinding,
};
pub use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationEntityKey, WorthQueryApplicationEntitySeed,
    WorthQueryApplicationRelationSeed, WorthQueryPrimaryGraphBootstrap,
};
pub use worth_query_host::facade::{
    worth_query_operation, worth_query_portable_type, worth_query_structured_value_binding,
};

pub use super::super::super::{
    retention_entry::{DOCUMENT_IDENTITY, RELATED_DOCUMENT_IDENTITY},
    schema::{Document, DocumentIdentityField, DocumentRetentionSchema, Principal},
};
pub use super::super::declaration::{
    WorkflowAuthoringGrant, WorkflowGrantActionField, WorkflowGrantDelegationLimitField,
    WorkflowGrantGrantee, WorkflowGrantGrantor, WorkflowGrantIdentityField,
    WorkflowGrantNotAfterField, WorkflowGrantNotBeforeField, WorkflowGrantPurposeField,
    WorkflowGrantRelated, WorkflowGrantResource, WorkflowGrantStatusField,
    WorkflowGrantWorkflowField,
};

worth_query_capability_context!(pub WorkflowAdvanceContext in DocumentRetentionSchema);
worth_query_capability_provenance!(pub WorkflowAdvanceProvenance in DocumentRetentionSchema);
worth_query_capability!(pub WorkflowAdvanceCapability in DocumentRetentionSchema);
worth_query_capability!(pub WorkflowApprovalCapability in DocumentRetentionSchema);

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct WorkflowAdvanceInput {
    pub document_identity: String,
}

worth_query_portable_type!(WorkflowAdvanceInput => "worth.query.certification.workflow-advance-input.v1");
worth_query_structured_value_binding!(pub WorkflowAdvanceInputBinding for WorkflowAdvanceInput {
    identity: "worth.query.certification.workflow-advance-input.v1"
});
worth_query_operation!(pub WorkflowAdvanceOperation for DocumentRetentionSchema, input WorkflowAdvanceInputBinding);

impl ApplicationCapabilityRequest<DocumentRetentionSchema, WorkflowAdvanceCapability>
    for WorkflowAdvanceInput
{
    type Scope = Document;
    type Context = WorkflowAdvanceContext;

    fn capability_request(
        &self,
    ) -> Result<
        ApplicationCapabilityRequestProjection<
            DocumentRetentionSchema,
            Document,
            WorkflowAdvanceContext,
        >,
        ApplicationCapabilityRequestProjectionDenial,
    > {
        Ok(ApplicationCapabilityRequestProjection::new(
            ApplicationCapabilityEntitySelector::new(
                select_field::<_, _, _, String, _, _>(
                    super::super::super::schema::RetentionModel,
                    Document,
                    super::super::super::retention_entry::DocumentFacts,
                    "DocumentIdentityField",
                ),
                encoded(self.document_identity.clone()),
            )
            .unwrap(),
            encoded("advance-workflow-instance".to_owned()),
            encoded("reviewed-document".to_owned()),
            ApplicationCapabilityRequestContext::new(WorkflowAdvanceContext::reference()),
        )
        .related_entity(ApplicationCapabilityRelatedEntitySelector::new(
            WorkflowGrantRelated::reference(),
            ApplicationCapabilityEntitySelector::new(
                select_field::<_, _, _, String, _, _>(
                    super::super::super::schema::RetentionModel,
                    Document,
                    super::super::super::retention_entry::DocumentFacts,
                    "DocumentIdentityField",
                ),
                encoded(RELATED_DOCUMENT_IDENTITY.to_owned()),
            )
            .unwrap(),
        )))
    }
}

impl ApplicationCapabilityRequest<DocumentRetentionSchema, WorkflowApprovalCapability>
    for WorkflowAdvanceInput
{
    type Scope = Document;
    type Context = WorkflowAdvanceContext;

    fn capability_request(
        &self,
    ) -> Result<
        ApplicationCapabilityRequestProjection<
            DocumentRetentionSchema,
            Document,
            WorkflowAdvanceContext,
        >,
        ApplicationCapabilityRequestProjectionDenial,
    > {
        Ok(ApplicationCapabilityRequestProjection::new(
            ApplicationCapabilityEntitySelector::new(
                select_field::<_, _, _, String, _, _>(
                    super::super::super::schema::RetentionModel,
                    Document,
                    super::super::super::retention_entry::DocumentFacts,
                    "DocumentIdentityField",
                ),
                encoded(self.document_identity.clone()),
            )
            .unwrap(),
            encoded("approve-workflow-transition".to_owned()),
            encoded("reviewed-document".to_owned()),
            ApplicationCapabilityRequestContext::new(WorkflowAdvanceContext::reference()),
        ))
    }
}

pub fn install_members(
    schema: ApplicationSchemaDeclarationBuilder<DocumentRetentionSchema>,
) -> ApplicationSchemaDeclarationBuilder<DocumentRetentionSchema> {
    schema
        .capability_context(WorkflowAdvanceContext::reference())
        .capability_provenance(WorkflowAdvanceProvenance::reference())
        .operation(
            WorkflowAdvanceOperation::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(WorkflowAdvanceOperation::reference(), 512)
        .operation_read_field(
            WorkflowAdvanceOperation::reference(),
            select_field::<_, _, _, String, _, _>(
                super::super::super::schema::RetentionModel,
                Document,
                super::super::super::retention_entry::DocumentFacts,
                "DocumentIdentityField",
            ),
        )
}

pub fn seed(graph: &mut WorthQueryPrimaryGraphBootstrap<DocumentRetentionSchema>) {
    graph
        .bind_entity(
            WorthQueryApplicationEntitySeed::new(
                WorkflowAuthoringGrant::reference(),
                entity_key("workflow-advance-grant"),
            )
            .field(
                select_field::<_, _, _, <WorkflowGrantIdentityField as RecordSelection>::Value, _, _>(super::super::declaration::WorkflowGrants, WorkflowAuthoringGrant, super::super::declaration::WorkflowAuthoringGrantFacts, "WorkflowGrantIdentityField"),
                "workflow-advance-grant".to_owned().into(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(super::super::declaration::WorkflowGrants, WorkflowAuthoringGrant, super::super::declaration::WorkflowAuthoringGrantFacts, "WorkflowGrantActionField"),
                "advance-workflow-instance".to_owned(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(super::super::declaration::WorkflowGrants, WorkflowAuthoringGrant, super::super::declaration::WorkflowAuthoringGrantFacts, "WorkflowGrantPurposeField"),
                "reviewed-document".to_owned(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(super::super::declaration::WorkflowGrants, WorkflowAuthoringGrant, super::super::declaration::WorkflowAuthoringGrantFacts, "WorkflowGrantStatusField"),
                "active".to_owned(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(super::super::declaration::WorkflowGrants, WorkflowAuthoringGrant, super::super::declaration::WorkflowAuthoringGrantFacts, "WorkflowGrantWorkflowField"),
                DOCUMENT_IDENTITY.to_owned(),
            )
            .field(
                select_field::<_, _, _, u64, _, _>(super::super::declaration::WorkflowGrants, WorkflowAuthoringGrant, super::super::declaration::WorkflowAuthoringGrantFacts, "WorkflowGrantNotBeforeField"),
                0_u64,
            )
            .field(
                select_field::<_, _, _, u64, _, _>(super::super::declaration::WorkflowGrants, WorkflowAuthoringGrant, super::super::declaration::WorkflowAuthoringGrantFacts, "WorkflowGrantNotAfterField"),
                u64::MAX,
            )
            .field(
                select_field::<_, _, _, u64, _, _>(super::super::declaration::WorkflowGrants, WorkflowAuthoringGrant, super::super::declaration::WorkflowAuthoringGrantFacts, "WorkflowGrantDelegationLimitField"),
                0_u64,
            ),
        )
        .expect("workflow advance grant must seed");
    graph
        .bind_relation(WorthQueryApplicationRelationSeed::new(
            WorkflowGrantResource::reference(),
            "workflow-advance-grant-resource",
            entity_key::<WorkflowAuthoringGrant>("workflow-advance-grant"),
            entity_key::<Document>("document-row-1"),
        ))
        .expect("workflow advance resource must seed");
    graph
        .bind_relation(WorthQueryApplicationRelationSeed::new(
            WorkflowGrantRelated::reference(),
            "workflow-advance-grant-related",
            entity_key::<WorkflowAuthoringGrant>("workflow-advance-grant"),
            entity_key::<Document>("document-row-2"),
        ))
        .expect("workflow advance related subject must seed");
    graph
        .bind_relation(WorthQueryApplicationRelationSeed::new(
            WorkflowGrantGrantor::reference(),
            "workflow-advance-grant-grantor",
            entity_key::<Principal>("document-retention-operator"),
            entity_key::<WorkflowAuthoringGrant>("workflow-advance-grant"),
        ))
        .expect("workflow advance grantor must seed");
    graph
        .bind_relation(WorthQueryApplicationRelationSeed::new(
            WorkflowGrantGrantee::reference(),
            "workflow-advance-grant-grantee",
            entity_key::<Principal>("document-retention-operator"),
            entity_key::<WorkflowAuthoringGrant>("workflow-advance-grant"),
        ))
        .expect("workflow advance grantee must seed");
    graph
        .bind_entity(
            WorthQueryApplicationEntitySeed::new(
                WorkflowAuthoringGrant::reference(),
                entity_key("workflow-approval-grant"),
            )
            .field(
                select_field::<_, _, _, <WorkflowGrantIdentityField as RecordSelection>::Value, _, _>(super::super::declaration::WorkflowGrants, WorkflowAuthoringGrant, super::super::declaration::WorkflowAuthoringGrantFacts, "WorkflowGrantIdentityField"),
                "workflow-approval-grant".to_owned().into(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(super::super::declaration::WorkflowGrants, WorkflowAuthoringGrant, super::super::declaration::WorkflowAuthoringGrantFacts, "WorkflowGrantActionField"),
                "approve-workflow-transition".to_owned(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(super::super::declaration::WorkflowGrants, WorkflowAuthoringGrant, super::super::declaration::WorkflowAuthoringGrantFacts, "WorkflowGrantPurposeField"),
                "reviewed-document".to_owned(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(super::super::declaration::WorkflowGrants, WorkflowAuthoringGrant, super::super::declaration::WorkflowAuthoringGrantFacts, "WorkflowGrantStatusField"),
                "active".to_owned(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(super::super::declaration::WorkflowGrants, WorkflowAuthoringGrant, super::super::declaration::WorkflowAuthoringGrantFacts, "WorkflowGrantWorkflowField"),
                DOCUMENT_IDENTITY.to_owned(),
            )
            .field(
                select_field::<_, _, _, u64, _, _>(super::super::declaration::WorkflowGrants, WorkflowAuthoringGrant, super::super::declaration::WorkflowAuthoringGrantFacts, "WorkflowGrantNotBeforeField"),
                0_u64,
            )
            .field(
                select_field::<_, _, _, u64, _, _>(super::super::declaration::WorkflowGrants, WorkflowAuthoringGrant, super::super::declaration::WorkflowAuthoringGrantFacts, "WorkflowGrantNotAfterField"),
                u64::MAX,
            )
            .field(
                select_field::<_, _, _, u64, _, _>(super::super::declaration::WorkflowGrants, WorkflowAuthoringGrant, super::super::declaration::WorkflowAuthoringGrantFacts, "WorkflowGrantDelegationLimitField"),
                0_u64,
            ),
        )
        .expect("workflow approval grant must seed");
    graph
        .bind_relation(WorthQueryApplicationRelationSeed::new(
            WorkflowGrantResource::reference(),
            "workflow-approval-grant-resource",
            entity_key::<WorkflowAuthoringGrant>("workflow-approval-grant"),
            entity_key::<Document>("document-row-1"),
        ))
        .expect("workflow approval resource must seed");
    graph
        .bind_relation(WorthQueryApplicationRelationSeed::new(
            WorkflowGrantGrantor::reference(),
            "workflow-approval-grant-grantor",
            entity_key::<Principal>("document-retention-operator"),
            entity_key::<WorkflowAuthoringGrant>("workflow-approval-grant"),
        ))
        .expect("workflow approval grantor must seed");
    graph
        .bind_relation(WorthQueryApplicationRelationSeed::new(
            WorkflowGrantGrantee::reference(),
            "workflow-approval-grant-grantee",
            entity_key::<Principal>("document-retention-operator"),
            entity_key::<WorkflowAuthoringGrant>("workflow-approval-grant"),
        ))
        .expect("workflow approval grantee must seed");
    graph
        .bind_relation(WorthQueryApplicationRelationSeed::new(
            WorkflowGrantGrantee::reference(),
            "workflow-reviewer-grantee",
            entity_key::<Principal>("document-retention-reviewer"),
            entity_key::<WorkflowAuthoringGrant>("workflow-approval-grant"),
        ))
        .expect("the separate reviewer receives the real approval grant");
    graph
        .bind_relation(WorthQueryApplicationRelationSeed::new(
            super::super::declaration::WorkflowDocumentOwner::reference(),
            "workflow-reviewer-subject",
            entity_key::<Principal>("document-retention-reviewer"),
            entity_key::<Document>("document-row-1"),
        ))
        .expect("reviewer has the capability's declared subject path");
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        WorkflowGrantGrantee::reference(), "workflow-reviewer-authoring-grantee",
        entity_key::<Principal>("document-retention-reviewer"),
        entity_key::<WorkflowAuthoringGrant>("workflow-authoring-grant")))
        .expect("reviewer can independently author a proposal; its identity still cannot replace another actor's intent");
}

pub fn encoded(value: String) -> ApplicationEncodedScalarValue<StringApplicationValueBinding> {
    ApplicationEncodedScalarValue::try_new(value)
        .expect("workflow advance fixture text must encode")
}

pub fn entity_key<Entity>(
    value: &str,
) -> WorthQueryApplicationEntityKey<DocumentRetentionSchema, Entity> {
    WorthQueryApplicationEntityKey::new(value).expect("workflow advance fixture key must be valid")
}
