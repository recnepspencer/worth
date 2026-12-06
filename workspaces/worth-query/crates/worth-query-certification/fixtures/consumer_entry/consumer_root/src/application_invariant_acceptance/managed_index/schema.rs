//! The source universe and external principal are actual installed graph meaning.
use crate::application_invariant_acceptance::catalog_authorization;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
mod storage_model {
    include!("schema/records.rs");
}
use super::{boxes, directory, mutation, prefix, query};
pub use storage_model::*;
use worth_query_decl::facade::{application_schema::*, authentication::*};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Catalog;
impl worth_query_decl::facade::application_schema::fragment::Fragment for Catalog {
    type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
    const NAME: &'static str = "Catalog";
    type Bindings = worth_query_decl::facade::application_schema::fragment::NoBindings;
    type Members = (CatalogContribution,);
}
impl worth_query_decl::facade::application_schema::ApplicationSchema for Catalog {
    const OWNER: &'static str = "worth.query.consumer.managed-catalog";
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
    type Contributions = (CatalogContribution,);
}

pub struct CatalogContribution;
impl worth_query_decl::facade::application_schema::ApplicationSchemaContribution<Catalog>
    for CatalogContribution
{
    const IDENTITY:
        worth_query_decl::facade::application_schema::ApplicationSchemaContributionIdentity =
        worth_query_decl::facade::application_schema::ApplicationSchemaContributionIdentity::new(
            "worth.query.consumer.managed-catalog.contribution.v1",
        );
    type Members = (
        CatalogRecords,
        boxes::access::grants::BoxGrantRecords,
        CatalogContributionContracts,
    );
}
impl CatalogContribution {
    pub fn reference(
    ) -> worth_query_decl::facade::application_schema::ApplicationSchemaContributionRef<Catalog, Self>
    {
        worth_query_decl::facade::application_schema::ApplicationSchemaContributionRef::from_contribution()
    }
}
pub struct CatalogContributionContracts;
impl worth_query_decl::facade::application_schema::fragment::Registration<Catalog>
    for CatalogContributionContracts
{
    fn register(
        schema: worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationBuilder<
            Catalog,
        >,
    ) -> Result<
        worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationBuilder<Catalog>,
        worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationDenial,
    > {
        let schema = catalog_authorization::declare_editor(
            schema,
            Principal::reference(),
            Directory::reference(),
            Directory::editor(),
            Directory::parent(),
        );
        Ok(directory::declare(mutation::declare(boxes::declare(
            schema
                .principal_binding(CatalogPrincipal::reference())
                .application_query(query::guarded_source_definition())
                .application_query_binding::<query::SourceBinding>()
                .application_query(query::prefix_definition())
                .application_query_binding::<query::PrefixBinding>()
                .application_query_binding::<query::PrefixAliasBinding>()
                .managed_index(ApplicationManagedIndexDefinition::<
                    Catalog,
                    prefix::PrefixIndex,
                >::new()),
        ))))
    }
}

use worth_query_decl::facade::application_query::ApplicationManagedIndexDefinition;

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
    const IDENTITY_NAME: &'static str = "managed-catalog.name.v1";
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
                    select_field::<_, _, _, <ExternalIdentityField as RecordSelection>::Value, _, _>(CatalogRecords, ExternalMapping, ExternalIdentity, "ExternalIdentityField"),
                ),
                mapping_status: ApplicationPrincipalMappingStatusRequirement::from_field(
                    select_field::<_, _, _, <MappingStatusField as RecordSelection>::Value, _, _>(CatalogRecords, ExternalMapping, ExternalIdentity, "MappingStatusField"),
                ),
                target: ApplicationPrincipalTargetRequirement::from_relation(
                    MappingTarget::reference(),
                ),
                principal_identity: ApplicationPrincipalIdentityRequirement::from_field(
                    select_field::<_, _, _, u64, _, _>(CatalogRecords, Principal, PrincipalFacts, "PrincipalIdentityField"),
                ),
            },
        )
    }
}
