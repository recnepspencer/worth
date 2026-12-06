use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace, application_schema::fragment::*,
    authentication::*, worth_query_identity, worth_query_identity_namespace,
    worth_query_native_scalar_bindings, worth_query_principal_binding,
    worth_query_structured_value_binding, WorthQuery, WorthQueryRecord, WorthQueryRelation,
    WorthQueryRow, WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::WorthQueryOperationBodyDenial;

pub const COLLECTION: &str = "documents";
pub const DOCUMENTS: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("directory-footprint.documents.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.directory-footprint",
    name = "directory_footprint",
    members(super::program::DocumentContribution)
)]
pub struct DocumentSchema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(fragment, name = "documents", bindings = Codecs, members(Owner, Mapping, Collection, Document))]
pub struct Records;

worth_query_native_scalar_bindings!(pub Codecs);
impl Scalar<WorthQueryExternalPrincipalIdentity> for Codecs {
    type Binding = WorthQueryExternalPrincipalIdentityBinding;
    const WRITABLE: bool = false;
}
impl Scalar<WorthQueryPrincipalMappingStatus> for Codecs {
    type Binding = WorthQueryPrincipalMappingStatusBinding;
}

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(OwnerFacts), reference(DocumentSchema, Records))]
pub struct Owner;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MappingFacts),
    relations(MappingOwner),
    reference(DocumentSchema, Records)
)]
pub struct Mapping;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(CollectionFacts),
    relations(CollectionDocuments),
    reference(DocumentSchema, Records)
)]
pub struct Collection;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(DocumentFacts), reference(DocumentSchema, Records))]
pub struct Document;

#[derive(WorthQueryRelation)]
#[worth_query(to = Owner, from = Mapping, reference(DocumentSchema, Records))]
pub struct MappingOwner;

#[derive(WorthQueryRelation)]
#[worth_query(to = Document, from = Collection, reference(DocumentSchema, Records))]
pub struct CollectionDocuments;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = OwnerFacts, fragment = Records, entity = Owner)]
pub struct OwnerRow {
    #[worth_query(equality, read_only)]
    pub id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = Records, entity = Mapping)]
pub struct MappingRow {
    #[worth_query(equality)]
    pub identity: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    pub status: WorthQueryPrincipalMappingStatus,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = CollectionFacts, fragment = Records, entity = Collection)]
pub struct CollectionRow {
    #[worth_query(equality, unique, read_only)]
    pub name: String,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = DocumentFacts, fragment = Records, entity = Document)]
pub struct DocumentRow {
    #[worth_query(equality, unique, read_only)]
    pub id: u64,
    pub revision: u64,
    pub body: String,
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(DOCUMENTS, denial)
});

worth_query_principal_binding! {
    pub OwnerBinding in DocumentSchema, mapping Mapping => Owner {
        identity: MappingRow::COL.identity,
        status: MappingRow::COL.status,
        target: MappingOwner,
        principal: OwnerRow::COL.id,
    }
    context pub Author {
        idempotency: u64 = worth_query_identity!(DOCUMENTS, idempotency),
        denial: BodyDenial,
    }
}

#[derive(Clone, Debug, Eq, PartialEq, WorthQueryRow)]
#[worth_query(schema = DocumentSchema, root = Document, namespace = DOCUMENTS, member)]
pub struct DocumentView {
    #[worth_query(field = DocumentRow::COL.id)]
    pub id: u64,
    #[worth_query(field = DocumentRow::COL.body)]
    pub body: String,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = DocumentSchema, context = Author, namespace = DOCUMENTS, member,
    result = DocumentView, public = true, root = Document,
    scope = CollectionRow::COL.name, root_path(CollectionDocuments),
    order_by(DocumentView::id(), Ascending), limits = 32768,
)]
pub struct ReadCollection {
    #[worth_query(scope)]
    pub collection: String,
}
