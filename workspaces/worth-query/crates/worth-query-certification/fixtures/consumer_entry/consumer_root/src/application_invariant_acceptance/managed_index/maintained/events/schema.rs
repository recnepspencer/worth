//! The nested text capability has an exact composition and schema identity.
use crate::application_invariant_acceptance::catalog_authorization;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
#[path = "schema/records.rs"]
mod storage_model;
use super::{authoring, history, mutation, paths, plain, prefix, query, rule};
pub use storage_model::*;
use worth_query_decl::facade::{
    application_query::ApplicationManagedIndexDefinition, application_schema::*, authentication::*,
};
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Catalog;
impl worth_query_decl::facade::application_schema::fragment::Fragment for Catalog {
    type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
    const NAME: &'static str = "Catalog";
    type Bindings = worth_query_decl::facade::application_schema::fragment::NoBindings;
    type Members = (super::composition::Contribution,);
}
impl worth_query_decl::facade::application_schema::ApplicationSchema for Catalog {
    const OWNER: &'static str = super::SCHEMA_OWNER;
    const NAME: &'static str = "Catalog";
    const MAJOR: u32 = 1;
    const MINOR: u32 = 0;
    fn declaration() -> Result<
        worth_query_decl::facade::application_schema::ApplicationSchemaDeclaration<Self>,
        worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationDenial,
    > {
        worth_query_decl::facade::application_schema::fragment::declare(Self)
    }
    fn visit_compensating_action<
        V: worth_query_decl::facade::application_aftermath::ApplicationCorrectionVisitor<Self>,
    >(
        source: std::any::TypeId,
        visitor: V,
    ) -> V::Output {
        worth_query_decl::facade::application_schema::fragment::visit_compensating_action(
            Self, source, visitor,
        )
    }
}
impl worth_query_decl::facade::application_schema::ApplicationSchemaComposition for Catalog {
    type Contributions = (super::composition::Contribution,);
}

pub(super) fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Catalog>,
) -> ApplicationSchemaDeclarationBuilder<Catalog> {
    let schema = catalog_authorization::declare_editor(
        schema,
        Principal::reference(),
        Directory::reference(),
        Directory::editor(),
        Directory::parent(),
    );
    let schema = schema
        .derived_relation(
            LiveItems::reference(),
            ApplicationDerivedRelation::ordered_events(
                Previous::reference(),
                Contains::reference(),
                Retires::reference(),
            ),
            super::source_graph_laws(),
        )
        .principal_binding(CatalogPrincipal::reference());
    paths::declare(history::declare(plain::declare(authoring::declare(
        mutation::declare(schema),
    ))))
    .application_query(query::source_definition())
    .application_query_binding::<query::SourceBinding>()
    .application_query(query::prefix_definition())
    .application_query_binding::<query::PrefixBinding>()
    .managed_index(ApplicationManagedIndexDefinition::<
        Catalog,
        prefix::PrefixIndex,
    >::new())
    .pipe_variants()
    .invariant(rule::definition())
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CatalogName(String);
impl From<String> for CatalogName {
    fn from(value: String) -> Self {
        Self(value)
    }
}
impl From<&str> for CatalogName {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}
impl From<CatalogName> for String {
    fn from(value: CatalogName) -> Self {
        value.0
    }
}
impl CatalogName {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
pub struct NameBinding;
impl ApplicationScalarValueBinding for NameBinding {
    type Value = CatalogName;
    type Unit = ();
    type Decode = ApplicationValueDecodeAvailable;
    type Identity = ApplicationValueIsNotIdentity;
    type SignedAggregate = ApplicationValueSignedAggregateUnavailable;
    const IDENTITY_NAME: &'static str = "nested-catalog.name.v1";
    const SCALAR_FAMILY: worth_query_decl::facade::application_schema::ScalarAspectType =
        worth_query_decl::facade::application_schema::ScalarAspectType::String;
    const SUPPORTS_ADMITTED_DECODE: bool = <String as CanonicalValue>::SUPPORTS_ADMISSION;
    fn validate(_: &CatalogName) -> Result<(), ApplicationValueValidationDenial> {
        Ok(())
    }
    fn canonical_contract() -> Option<ApplicationCanonicalValueContract> {
        Some(ApplicationCanonicalValueContract::of::<String>(
            ValueDecodeBounds::new(2048, 1024, 8, 8),
        ))
    }
    fn encode(value: &CatalogName) -> Result<ApplicationValue, ApplicationValueEncodeDenial> {
        encode_canonical_value(&value.0, ValueDecodeBounds::new(2048, 1024, 8, 8))
            .map(|text| ApplicationValue::String(text.into()))
            .map_err(|cause| ApplicationValueEncodeDenial::Canonical {
                binding_identity: Self::IDENTITY,
                cause,
            })
    }
}
impl ApplicationReadableScalarValueBinding for NameBinding {
    fn decode(raw: &ApplicationValue) -> Result<CatalogName, ApplicationValueDecodeDenial> {
        decode_application_canonical_value::<String>(
            raw,
            ValueDecodeBounds::new(2048, 1024, 8, 8),
            Self::IDENTITY,
        )
        .map(CatalogName)
    }
    fn decode_admitted(
        raw: &ApplicationValue,
        work: &mut ValueDecodeAdmission<'_>,
    ) -> Result<CatalogName, ApplicationValueDecodeDenial> {
        decode_application_canonical_value_with_admission::<String>(
            raw,
            ValueDecodeBounds::new(2048, 1024, 8, 8),
            Self::IDENTITY,
            work,
        )
        .map(CatalogName)
    }
}

pub struct CatalogPrincipal;
impl CatalogPrincipal {
    pub fn reference() -> ApplicationPrincipalBindingRef<
        Catalog,
        Self,
        ExternalMapping,
        Principal,
        <PrincipalIdentityField as RecordSelection>::Value,
        <PrincipalIdentityField as RecordSelection>::Binding,
    > {
        ApplicationPrincipalBindingRef::from_requirements(
            "CatalogPrincipal",
            ApplicationPrincipalBindingRequirements {
                mapping_identity: ApplicationPrincipalMappingIdentityRequirement::from_field(
                    select_external_identity_field(),
                ),
                mapping_status: ApplicationPrincipalMappingStatusRequirement::from_field(
                    select_mapping_status_field(),
                ),
                target: ApplicationPrincipalTargetRequirement::from_relation(
                    MappingTarget::reference(),
                ),
                principal_identity: ApplicationPrincipalIdentityRequirement::from_field(
                    select_principal_identity_field(),
                ),
            },
        )
    }
}

trait Variants {
    fn pipe_variants(self) -> Self;
}
impl Variants for ApplicationSchemaDeclarationBuilder<Catalog> {
    fn pipe_variants(self) -> Self {
        if super::VARIANT_SOURCES {
            super::variants::declare(self)
        } else {
            self
        }
    }
}
pub struct LiveItems;
impl LiveItems {
    pub fn reference() -> ApplicationDerivedRelationRef<Catalog, Self, Directory, Item> {
        ApplicationDerivedRelationRef::from_schema_identifiers("LiveItems", "Directory", "Item")
    }
}
