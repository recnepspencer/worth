//! One record model owns field lowering and reusable scalar bindings.
use super::*;
use worth_query_decl::facade::application_schema::{fragment::*, *};
#[derive(Clone, Copy)]
pub struct StorageModel;
impl Fragment for StorageModel {
    type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
    const NAME: &'static str = "storage_model";
    type Bindings = StorageModelBindings;
    type Members = (ExternalMapping, Principal, Document);
}
pub struct StorageModelBindings;
impl BindingSet for StorageModelBindings {
    type Work<'a> = ValueDecodeAdmission<'a>;
    fn with_admission<T>(
        work: &mut Self::Work<'_>,
        run: impl FnOnce(&mut ValueDecodeAdmission<'_>) -> T,
    ) -> T {
        run(work)
    }
}
impl Scalar<WorthQueryExternalPrincipalIdentity> for StorageModelBindings {
    type Binding = WorthQueryExternalPrincipalIdentityBinding;

    const WRITABLE: bool = false;
}
impl Scalar<WorthQueryPrincipalMappingStatus> for StorageModelBindings {
    type Binding = WorthQueryPrincipalMappingStatusBinding;

    const WRITABLE: bool = true;
}
impl Scalar<u64> for StorageModelBindings {
    type Binding = U64ApplicationValueBinding;

    const WRITABLE: bool = true;
}
impl Scalar<String> for StorageModelBindings {
    type Binding = StringApplicationValueBinding;

    const WRITABLE: bool = false;
}
impl Scalar<SwallowingValue> for StorageModelBindings {
    type Binding = NestedBinding;

    const WRITABLE: bool = true;
}
#[derive(Clone, Copy)]
pub struct ExternalMapping;
impl Entity for ExternalMapping {
    type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
    const NAME: &'static str = "ExternalMapping";
    type Aspects = (ExternalIdentity,);
    type Relations = (MappingTarget,);
}
impl ExternalMapping {
    pub fn reference() -> ApplicationEntityRef<AdmissionSchema, Self> {
        entity(StorageModel, Self)
    }
}
#[derive(Clone, Copy)]
pub struct Principal;
impl Entity for Principal {
    type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
    const NAME: &'static str = "Principal";
    type Aspects = (PrincipalFacts,);
    type Relations = ();
}
impl Principal {
    pub fn reference() -> ApplicationEntityRef<AdmissionSchema, Self> {
        entity(StorageModel, Self)
    }
}
#[derive(Clone, Copy)]
pub struct Document;
impl Entity for Document {
    type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
    const NAME: &'static str = "Document";
    type Aspects = (DocumentFacts,);
    type Relations = (ChildLink,);
}
impl Document {
    pub fn reference() -> ApplicationEntityRef<AdmissionSchema, Self> {
        entity(StorageModel, Self)
    }
}
pub struct ExternalIdentity;
impl Aspect for ExternalIdentity {
    const NAME: &'static str = "ExternalIdentity";
    type Row = ExternalIdentityValue;
}
impl ExternalIdentity {
    pub fn reference() -> AspectSelection<StorageModel, ExternalMapping, Self> {
        aspect(StorageModel, ExternalMapping, Self)
    }
}
pub struct ExternalIdentityValue {
    pub external_identity_field: WorthQueryExternalPrincipalIdentity,
    pub mapping_status_field: WorthQueryPrincipalMappingStatus,
}
impl Record<ExternalIdentityValue> for StorageModelBindings {
    fn record() -> impl Shape<ExternalIdentityValue, Self> {
        field("ExternalIdentityField", |row: &ExternalIdentityValue| {
            row.external_identity_field.clone()
        })
        .equality_queryable(true)
        .and("MappingStatusField", |row: &ExternalIdentityValue| {
            row.mapping_status_field
        })
        .equality_queryable(true)
        .build(
            |external_identity_field, mapping_status_field, _: &mut ValueDecodeAdmission<'_>| {
                Ok::<_, std::convert::Infallible>(ExternalIdentityValue {
                    external_identity_field,
                    mapping_status_field,
                })
            },
        )
    }
}
pub struct PrincipalFacts;
impl Aspect for PrincipalFacts {
    const NAME: &'static str = "PrincipalFacts";
    type Row = PrincipalFactsValue;
}
impl PrincipalFacts {
    pub fn reference() -> AspectSelection<StorageModel, Principal, Self> {
        aspect(StorageModel, Principal, Self)
    }
}
pub struct PrincipalFactsValue {
    pub principal_identity_field: u64,
}
impl Record<PrincipalFactsValue> for StorageModelBindings {
    fn record() -> impl Shape<PrincipalFactsValue, Self> {
        field("PrincipalIdentityField", |row: &PrincipalFactsValue| {
            row.principal_identity_field
        })
        .equality_queryable(true)
        .read_only()
        .build(
            |principal_identity_field, _: &mut ValueDecodeAdmission<'_>| {
                Ok::<_, std::convert::Infallible>(PrincipalFactsValue {
                    principal_identity_field,
                })
            },
        )
    }
}
pub struct DocumentFacts;
impl Aspect for DocumentFacts {
    const NAME: &'static str = "DocumentFacts";
    type Row = DocumentFactsValue;
}
impl DocumentFacts {
    pub fn reference() -> AspectSelection<StorageModel, Document, Self> {
        aspect(StorageModel, Document, Self)
    }
}
pub struct DocumentFactsValue {
    pub document_identity_field: String,
    pub document_value_field: SwallowingValue,
    pub counter_field: u64,
}
impl Record<DocumentFactsValue> for StorageModelBindings {
    fn record() -> impl Shape<DocumentFactsValue, Self> {
        field("DocumentIdentityField", |row: &DocumentFactsValue| {
            row.document_identity_field.clone()
        })
        .equality_queryable(true)
        .and("DocumentValueField", |row: &DocumentFactsValue| {
            row.document_value_field.clone()
        })
        .equality_queryable(true)
        .and("CounterField", |row: &DocumentFactsValue| row.counter_field)
        .equality_queryable(true)
        .build(
            |document_identity_field,
             document_value_field,
             counter_field,
             _: &mut ValueDecodeAdmission<'_>| {
                Ok::<_, std::convert::Infallible>(DocumentFactsValue {
                    document_identity_field,
                    document_value_field,
                    counter_field,
                })
            },
        )
    }
}
pub type ExternalIdentityField = FieldSelection<
    StorageModel,
    ExternalMapping,
    ExternalIdentity,
    WorthQueryExternalPrincipalIdentity,
>;
pub type MappingStatusField = FieldSelection<
    StorageModel,
    ExternalMapping,
    ExternalIdentity,
    WorthQueryPrincipalMappingStatus,
>;
pub type PrincipalIdentityField = FieldSelection<StorageModel, Principal, PrincipalFacts, u64>;
pub type DocumentIdentityField = FieldSelection<StorageModel, Document, DocumentFacts, String>;
pub type DocumentValueField =
    FieldSelection<StorageModel, Document, DocumentFacts, SwallowingValue>;
pub type CounterField = FieldSelection<StorageModel, Document, DocumentFacts, u64>;
pub struct MappingTarget;
impl Relation for MappingTarget {
    const NAME: &'static str = "MappingTarget";
    type To = Principal;
}
impl MappingTarget {
    pub fn reference() -> ApplicationRelationRef<AdmissionSchema, Self, ExternalMapping, Principal>
    {
        relation(StorageModel, ExternalMapping, Self)
    }
}
pub struct ChildLink;
impl Relation for ChildLink {
    const NAME: &'static str = "ChildLink";
    type To = Document;
}
impl ChildLink {
    pub fn reference() -> ApplicationRelationRef<AdmissionSchema, Self, Document, Document> {
        relation(StorageModel, Document, Self)
    }
}
