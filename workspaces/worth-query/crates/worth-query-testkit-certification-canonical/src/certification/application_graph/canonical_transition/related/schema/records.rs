//! One record model owns field lowering and reusable scalar bindings.
use super::*;
use worth_query_decl::facade::application_schema::{fragment::*, *};
#[derive(Clone, Copy)]
pub struct StorageModel;
impl Fragment for StorageModel {
    type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
    const NAME: &'static str = "storage_model";
    type Bindings = StorageModelBindings;
    type Members = (ExternalMapping, Principal, Document, Derived);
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

    const WRITABLE: bool = false;
}
impl Scalar<String> for StorageModelBindings {
    type Binding = StringApplicationValueBinding;

    const WRITABLE: bool = false;
}
impl Scalar<NestedValue> for StorageModelBindings {
    type Binding = NestedBinding;

    const WRITABLE: bool = true;
}
impl Scalar<output::DerivedValue> for StorageModelBindings {
    type Binding = output::DerivedBinding;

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
    pub fn reference() -> ApplicationEntityRef<CanonicalSchema, Self> {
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
    pub fn reference() -> ApplicationEntityRef<CanonicalSchema, Self> {
        entity(StorageModel, Self)
    }
}
#[derive(Clone, Copy)]
pub struct Document;
impl Entity for Document {
    type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
    const NAME: &'static str = "Document";
    type Aspects = (DocumentFacts,);
    type Relations = ();
}
impl Document {
    pub fn reference() -> ApplicationEntityRef<CanonicalSchema, Self> {
        entity(StorageModel, Self)
    }
}
#[derive(Clone, Copy)]
pub struct Derived;
impl Entity for Derived {
    type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
    const NAME: &'static str = "Derived";
    type Aspects = (DerivedFacts,);
    type Relations = (DerivedChildren,);
}
impl Derived {
    pub fn reference() -> ApplicationEntityRef<CanonicalSchema, Self> {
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
    pub document_value_field: NestedValue,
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
        .build(
            |document_identity_field, document_value_field, _: &mut ValueDecodeAdmission<'_>| {
                Ok::<_, std::convert::Infallible>(DocumentFactsValue {
                    document_identity_field,
                    document_value_field,
                })
            },
        )
    }
}
pub struct DerivedFacts;
impl Aspect for DerivedFacts {
    const NAME: &'static str = "DerivedFacts";
    type Row = DerivedFactsValue;
}
impl DerivedFacts {
    pub fn reference() -> AspectSelection<StorageModel, Derived, Self> {
        aspect(StorageModel, Derived, Self)
    }
}
pub struct DerivedFactsValue {
    pub derived_identity_field: String,
    pub derived_value_field: output::DerivedValue,
}
impl Record<DerivedFactsValue> for StorageModelBindings {
    fn record() -> impl Shape<DerivedFactsValue, Self> {
        field("DerivedIdentityField", |row: &DerivedFactsValue| {
            row.derived_identity_field.clone()
        })
        .equality_queryable(true)
        .and("DerivedValueField", |row: &DerivedFactsValue| {
            row.derived_value_field.clone()
        })
        .equality_queryable(true)
        .build(
            |derived_identity_field, derived_value_field, _: &mut ValueDecodeAdmission<'_>| {
                Ok::<_, std::convert::Infallible>(DerivedFactsValue {
                    derived_identity_field,
                    derived_value_field,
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
pub type DocumentValueField = FieldSelection<StorageModel, Document, DocumentFacts, NestedValue>;
pub type DerivedIdentityField = FieldSelection<StorageModel, Derived, DerivedFacts, String>;
pub type DerivedValueField =
    FieldSelection<StorageModel, Derived, DerivedFacts, output::DerivedValue>;
pub struct MappingTarget;
impl Relation for MappingTarget {
    const NAME: &'static str = "MappingTarget";
    type To = Principal;
}
impl MappingTarget {
    pub fn reference() -> ApplicationRelationRef<CanonicalSchema, Self, ExternalMapping, Principal>
    {
        relation(StorageModel, ExternalMapping, Self)
    }
}
pub struct DerivedChildren;
impl Relation for DerivedChildren {
    const NAME: &'static str = "DerivedChildren";
    type To = Derived;
}
impl DerivedChildren {
    pub fn reference() -> ApplicationRelationRef<CanonicalSchema, Self, Derived, Derived> {
        relation(StorageModel, Derived, Self)
    }
}
