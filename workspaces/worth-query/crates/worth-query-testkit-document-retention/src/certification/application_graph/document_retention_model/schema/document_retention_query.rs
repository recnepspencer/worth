//! The ordinary read that reports how many days a document is actually retained.
//!
//! Every court assertion about a performed or denied mutation is checked
//! against this read, so the evidence is the committed value rather than the
//! outcome variant alone.

pub use worth_query_host::facade::declaration;
pub use worth_query_host::facade::declaration::application_query::{
    ApplicationQueryBasisSupport, ApplicationQueryCardinality, ApplicationQueryDefinitionBuilder,
    ApplicationQueryDisclosureContract, ApplicationQueryLaneEligibility,
    ApplicationQueryResultFieldRef, ApplicationQueryResultShapeBuilder,
};
use worth_query_host::facade::declaration::application_schema::fragment::select_field;
pub use worth_query_host::facade::{
    worth_query_application_query, worth_query_portable_type, worth_query_structured_value_binding,
};

pub use super::{
    Document, DocumentFacts, DocumentIdentityField, DocumentRetentionField, DocumentRetentionSchema,
};

pub struct DocumentQueryParameters;
pub struct DocumentIdentitySlot;
pub struct DocumentRetentionSlot;
pub struct DocumentConditionRetentionSlot;
worth_query_portable_type!(DocumentIdentitySlot => "worth.query.certification.document-retention.identity-slot.v1");
worth_query_portable_type!(DocumentRetentionSlot => "worth.query.certification.document-retention.retention-slot.v1");
worth_query_portable_type!(DocumentConditionRetentionSlot => "worth.query.certification.document-retention.condition-retention-slot.v1");

/// One document as an ordinary read reports it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DocumentRetentionRow {
    pub identity: String,
    pub retention_days: u64,
}
worth_query_portable_type!(DocumentRetentionRow => "worth.query.certification.document-retention.row.v1");

worth_query_structured_value_binding!(pub DocumentQueryParametersBinding for DocumentQueryParameters {
    identity: "DocumentQueryParameters"
});
worth_query_structured_value_binding!(pub DocumentRetentionRowBinding for DocumentRetentionRow {
    identity: "worth.query.certification.document-retention.row.v1"
});
worth_query_structured_value_binding!(pub DocumentRetentionConditionBinding for bool {
    identity: "worth.query.certification.document-retention.condition.v1"
});
worth_query_application_query!(
    pub DocumentRetentionQuery for DocumentRetentionSchema,
    identity "DocumentRetentionQuery",
    parameters DocumentQueryParametersBinding,
    result DocumentRetentionRowBinding,
    scope Document => "Document",
    name "document_retention_query"
);
worth_query_application_query!(
    pub DocumentRetentionConditionQuery for DocumentRetentionSchema,
    identity "DocumentRetentionConditionQuery",
    parameters DocumentQueryParametersBinding,
    result DocumentRetentionConditionBinding,
    scope Document => "Document",
    name "document_retention_condition_query"
);

pub fn document_retention_query_definition() -> ApplicationQueryDefinitionBuilder<
    DocumentRetentionSchema,
    DocumentRetentionQuery,
    DocumentQueryParameters,
    DocumentRetentionRow,
    Document,
> {
    let shape = ApplicationQueryResultShapeBuilder::<
        DocumentRetentionSchema,
        DocumentRetentionQuery,
        Document,
        DocumentRetentionRow,
        DocumentRetentionRowBinding,
    >::new(Document::reference())
    .field(identity_result())
    .field(retention_result())
    .build();
    ApplicationQueryDefinitionBuilder::declare(DocumentRetentionQuery::reference())
        .root(Document::reference())
        .scope(Document::reference())
        .result_shape(shape)
        .cardinality(ApplicationQueryCardinality::ExactlyOne)
        .disclosure(ApplicationQueryDisclosureContract::public())
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
        .lanes(ApplicationQueryLaneEligibility::one_shot())
        .public()
}

pub fn document_retention_condition_query_definition() -> ApplicationQueryDefinitionBuilder<
    DocumentRetentionSchema,
    DocumentRetentionConditionQuery,
    DocumentQueryParameters,
    bool,
    Document,
> {
    let shape = ApplicationQueryResultShapeBuilder::<
        DocumentRetentionSchema,
        DocumentRetentionConditionQuery,
        Document,
        bool,
        DocumentRetentionConditionBinding,
    >::new(Document::reference())
    .field(condition_retention_result())
    .build();
    ApplicationQueryDefinitionBuilder::declare(DocumentRetentionConditionQuery::reference())
        .root(Document::reference())
        .scope(Document::reference())
        .result_shape(shape)
        .cardinality(ApplicationQueryCardinality::ExactlyOne)
        .disclosure(ApplicationQueryDisclosureContract::public())
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
        .lanes(ApplicationQueryLaneEligibility::one_shot())
        .public()
}

pub type ResultField<Slot, Field> =
    ApplicationQueryResultFieldRef<DocumentRetentionQuery, Slot, DocumentRetentionSchema, Field>;

pub fn identity_result() -> ResultField<DocumentIdentitySlot, DocumentIdentityField> {
    ApplicationQueryResultFieldRef::new(
        "identity",
        select_field::<_, _, _, String, _, _>(
            super::RetentionModel,
            Document,
            DocumentFacts,
            "DocumentIdentityField",
        ),
    )
}

pub fn retention_result() -> ResultField<DocumentRetentionSlot, DocumentRetentionField> {
    ApplicationQueryResultFieldRef::new(
        "retention",
        select_field::<_, _, _, u64, _, _>(
            super::RetentionModel,
            Document,
            DocumentFacts,
            "DocumentRetentionField",
        ),
    )
}

pub fn condition_retention_result() -> ApplicationQueryResultFieldRef<
    DocumentRetentionConditionQuery,
    DocumentConditionRetentionSlot,
    DocumentRetentionSchema,
    DocumentRetentionField,
> {
    ApplicationQueryResultFieldRef::new(
        "retention",
        select_field::<_, _, _, u64, _, _>(
            super::RetentionModel,
            Document,
            DocumentFacts,
            "DocumentRetentionField",
        ),
    )
}
