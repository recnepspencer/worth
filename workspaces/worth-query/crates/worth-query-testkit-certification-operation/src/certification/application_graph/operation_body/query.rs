// Governed readback uses the same declared field bindings as ordinary queries.
pub use super::schema::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
pub use worth_query_host::facade::{
    declaration::{application_query::*, application_schema::*},
    primary_graph::{
        WorthQueryApplicationProjection, WorthQueryApplicationProjectionDenial,
        WorthQueryApplicationProjectionRow,
    },
    worth_query_application_query, worth_query_portable_type,
};
pub use worth_query_testkit_document_retention::facade::document_retention_model::retention_entry::DocumentRetentionRead;
pub use worth_query_testkit_document_retention::facade::document_retention_model::schema::{
    DocumentQueryParameters, DocumentQueryParametersBinding, DocumentRetentionRow,
    DocumentRetentionRowBinding,
};

pub struct IdentitySlot;
pub struct RetentionSlot;
worth_query_portable_type!(IdentitySlot => "worth.query.body-court.identity-slot.v1");
worth_query_portable_type!(RetentionSlot => "worth.query.body-court.retention-slot.v1");
worth_query_application_query!(pub DocumentRetentionQuery for Schema: BodySchemaBinding,
    identity "DocumentRetentionQuery", parameters DocumentQueryParametersBinding,
    result DocumentRetentionRowBinding, scope Document => "Document", name "body_retention_read");

pub fn identity_result<Schema: BodySchemaBinding>() -> ApplicationQueryResultFieldRef<
    DocumentRetentionQuery,
    IdentitySlot,
    Schema,
    DocumentIdentityField,
> {
    ApplicationQueryResultFieldRef::new(
        "identity",
        select_field::<_, _, _, String, _, _>(
            BodyModel,
            Document,
            DocumentFacts,
            "DocumentIdentityField",
        ),
    )
}
pub fn retention_result<Schema: BodySchemaBinding>() -> ApplicationQueryResultFieldRef<
    DocumentRetentionQuery,
    RetentionSlot,
    Schema,
    DocumentRetentionField,
> {
    ApplicationQueryResultFieldRef::new(
        "retention",
        select_field::<_, _, _, u64, _, _>(
            BodyModel,
            Document,
            DocumentFacts,
            "DocumentRetentionField",
        ),
    )
}
pub fn document_retention_query_definition<const DESTINATION: u64>(
) -> ApplicationQueryDefinitionBuilder<
    DocumentRetentionSchema<DESTINATION>,
    DocumentRetentionQuery,
    DocumentQueryParameters,
    DocumentRetentionRow,
    Document,
> {
    let shape = ApplicationQueryResultShapeBuilder::<
        DocumentRetentionSchema<DESTINATION>,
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

impl<const DESTINATION: u64>
    WorthQueryApplicationProjection<DocumentRetentionSchema<DESTINATION>, DocumentRetentionQuery>
    for DocumentRetentionRow
{
    fn project(
        row: &WorthQueryApplicationProjectionRow<
            '_,
            DocumentRetentionSchema<DESTINATION>,
            DocumentRetentionQuery,
        >,
    ) -> Result<Self, WorthQueryApplicationProjectionDenial> {
        Ok(Self {
            identity: row.field(identity_result())?,
            retention_days: row.field(retention_result())?,
        })
    }
}
pub struct DocumentRetentionQueryBinding<const DESTINATION: u64>;
pub type Scope<const DESTINATION: u64> = ApplicationQueryFieldScope<DocumentIdentityField>;
impl<const DESTINATION: u64> ApplicationQueryBinding<DocumentRetentionSchema<DESTINATION>>
    for DocumentRetentionQueryBinding<DESTINATION>
{
    type Input = DocumentRetentionRead;
    type InputBinding =
        worth_query_testkit_document_retention::facade::document_retention_model::retention_entry::DocumentRetentionReadBinding;
    type Query = DocumentRetentionQuery;
    type ParameterBinding = DocumentQueryParametersBinding;
    type ResultBinding = DocumentRetentionRowBinding;
    type ScopeBinding = Scope<DESTINATION>;
    type PrincipalBinding = DocumentPrincipalBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    const IDENTITY: &'static str = "worth.query.body-court.read-binding.v1";
    const LIMITS: ApplicationQueryBindingLimits = ApplicationQueryBindingLimits::results(1);
    fn scope_field() -> DocumentIdentityField {
        select_field::<_, _, _, String, _, _>(
            BodyModel,
            Document,
            DocumentFacts,
            "DocumentIdentityField",
        )
    }
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        DocumentRetentionSchema<DESTINATION>,
        DocumentPrincipalBinding,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        DocumentPrincipalBinding::reference()
    }
}
impl<const DESTINATION: u64> ApplicationQueryIntent<DocumentRetentionSchema<DESTINATION>>
    for DocumentRetentionRead
{
    type Binding = DocumentRetentionQueryBinding<DESTINATION>;
    fn parameters(&self) -> ApplicationQueryParameterSet<DocumentRetentionQuery> {
        ApplicationQueryParameterSet::new()
    }
    fn into_scope(self) -> Scope<DESTINATION> {
        Scope::new(
            select_field::<_, _, _, String, _, _>(
                BodyModel,
                Document,
                DocumentFacts,
                "DocumentIdentityField",
            ),
            self.identity,
        )
    }
}
