//! One independently installed source field using the generated canonical binding.
pub use super::{
    binding::NestedBinding, derived_query, edit, model::*, output, producer, query, retire_source,
};
pub use declaration::{application_schema::*, authentication::*};
pub use storage_model::*;
pub use worth_query_host::facade::{declaration, *};

use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_decl::facade::application_schema::{
    fragment::{self, *},
    *,
};
#[derive(Clone, Copy)]
pub struct CanonicalSchema;
impl Fragment for CanonicalSchema {
    type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
    const NAME: &'static str = "CanonicalSchema";
    type Bindings = NoBindings;
    type Members = (CanonicalContribution,);
}
impl ApplicationSchema for CanonicalSchema {
    const OWNER: &'static str = "canonical_transition";
    const NAME: &'static str = <Self as Fragment>::NAME;
    const MAJOR: u32 = 1;
    const MINOR: u32 = 0;
    fn declaration(
    ) -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
        fragment::declare(Self)
    }
    fn visit_compensating_action<
        V: worth_query_decl::facade::application_aftermath::ApplicationCorrectionVisitor<Self>,
    >(
        source: std::any::TypeId,
        visitor: V,
    ) -> V::Output {
        fragment::visit_compensating_action(Self, source, visitor)
    }
}

impl ApplicationSchemaComposition for CanonicalSchema {
    type Contributions = <Self as Fragment>::Members;
}

pub struct CanonicalContribution;
impl ApplicationSchemaContribution<CanonicalSchema> for CanonicalContribution {
    const IDENTITY: ApplicationSchemaContributionIdentity =
        ApplicationSchemaContributionIdentity::new("canonical-transition.application.v1");
    type Members = (StorageModel, Contracts);
}
impl CanonicalContribution {
    pub const fn reference() -> ApplicationSchemaContributionRef<CanonicalSchema, Self> {
        ApplicationSchemaContributionRef::from_contribution()
    }
}
pub struct Contracts;
impl Registration<CanonicalSchema> for Contracts {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<CanonicalSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<CanonicalSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(schema
            .principal_binding(DocumentPrincipalBinding::reference())
            .application_query_binding::<query::ReadBinding>()
            .application_query(query::definition())
            .application_query_binding::<derived_query::ReadBinding>()
            .application_query(derived_query::definition())
            .operation(
                producer::Produce::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .operation_projection_work_budget(producer::Produce::reference(), 16)
            .operation_read_field(
                producer::Produce::reference(),
                select_field::<_, _, _, String, _, _>(
                    StorageModel,
                    Document,
                    DocumentFacts,
                    "DocumentIdentityField",
                ),
            )
            .operation_read_field(
                producer::Produce::reference(),
                select_field::<_, _, _, <DocumentValueField as RecordSelection>::Value, _, _>(
                    StorageModel,
                    Document,
                    DocumentFacts,
                    "DocumentValueField",
                ),
            )
            .operation_create(producer::Produce::reference(), Derived::reference())
            .operation_write(
                producer::Produce::reference(),
                select_field::<_, _, _, String, _, _>(
                    StorageModel,
                    Derived,
                    DerivedFacts,
                    "DerivedIdentityField",
                ),
            )
            .operation_write(
                producer::Produce::reference(),
                select_field::<_, _, _, <DerivedValueField as RecordSelection>::Value, _, _>(
                    StorageModel,
                    Derived,
                    DerivedFacts,
                    "DerivedValueField",
                ),
            )
            .application_mutation_binding::<producer::ProduceBinding>()
            .operation(
                producer::preserve::Preserve::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .operation_projection_work_budget(producer::preserve::Preserve::reference(), 32)
            .operation_read_field(
                producer::preserve::Preserve::reference(),
                select_field::<_, _, _, String, _, _>(
                    StorageModel,
                    Document,
                    DocumentFacts,
                    "DocumentIdentityField",
                ),
            )
            .operation_read_field(
                producer::preserve::Preserve::reference(),
                select_field::<_, _, _, <DocumentValueField as RecordSelection>::Value, _, _>(
                    StorageModel,
                    Document,
                    DocumentFacts,
                    "DocumentValueField",
                ),
            )
            .operation_read_entity(
                producer::preserve::Preserve::reference(),
                Derived::reference(),
            )
            .operation_read_field(
                producer::preserve::Preserve::reference(),
                select_field::<_, _, _, <DerivedValueField as RecordSelection>::Value, _, _>(
                    StorageModel,
                    Derived,
                    DerivedFacts,
                    "DerivedValueField",
                ),
            )
            .operation_write(
                producer::preserve::Preserve::reference(),
                select_field::<_, _, _, <DerivedValueField as RecordSelection>::Value, _, _>(
                    StorageModel,
                    Derived,
                    DerivedFacts,
                    "DerivedValueField",
                ),
            )
            .application_mutation_binding::<producer::preserve::Binding>()
            .operation(
                edit::Edit::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .operation_projection_work_budget(edit::Edit::reference(), 16)
            .operation_read_field(
                edit::Edit::reference(),
                select_field::<_, _, _, String, _, _>(
                    StorageModel,
                    Document,
                    DocumentFacts,
                    "DocumentIdentityField",
                ),
            )
            .operation_read_field(
                edit::Edit::reference(),
                select_field::<_, _, _, <DocumentValueField as RecordSelection>::Value, _, _>(
                    StorageModel,
                    Document,
                    DocumentFacts,
                    "DocumentValueField",
                ),
            )
            .operation_write(
                edit::Edit::reference(),
                select_field::<_, _, _, <DocumentValueField as RecordSelection>::Value, _, _>(
                    StorageModel,
                    Document,
                    DocumentFacts,
                    "DocumentValueField",
                ),
            )
            .application_mutation_binding::<edit::EditBinding>()
            .operation(
                retire_source::RetireSource::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .operation_projection_work_budget(retire_source::RetireSource::reference(), 16)
            .operation_read_entity(
                retire_source::RetireSource::reference(),
                Document::reference(),
            )
            .operation_read_field(
                retire_source::RetireSource::reference(),
                select_field::<_, _, _, String, _, _>(
                    StorageModel,
                    Document,
                    DocumentFacts,
                    "DocumentIdentityField",
                ),
            )
            .operation_delete(
                retire_source::RetireSource::reference(),
                Document::reference(),
            )
            .application_mutation_binding::<retire_source::RetireBinding>())
    }
}

pub struct DocumentPrincipalBinding;
impl DocumentPrincipalBinding {
    pub fn reference() -> ApplicationPrincipalBindingRef<
        CanonicalSchema,
        Self,
        ExternalMapping,
        Principal,
        <PrincipalIdentityField as RecordSelection>::Value,
        <PrincipalIdentityField as RecordSelection>::Binding,
    > {
        ApplicationPrincipalBindingRef::from_requirements(
            "DocumentPrincipalBinding",
            ApplicationPrincipalBindingRequirements {
                mapping_identity: ApplicationPrincipalMappingIdentityRequirement::from_field(
                    select_field::<_, _, _, <ExternalIdentityField as RecordSelection>::Value, _, _>(
                        StorageModel,
                        ExternalMapping,
                        ExternalIdentity,
                        "ExternalIdentityField",
                    ),
                ),
                mapping_status: ApplicationPrincipalMappingStatusRequirement::from_field(
                    select_field::<_, _, _, <MappingStatusField as RecordSelection>::Value, _, _>(
                        StorageModel,
                        ExternalMapping,
                        ExternalIdentity,
                        "MappingStatusField",
                    ),
                ),
                target: ApplicationPrincipalTargetRequirement::from_relation(
                    MappingTarget::reference(),
                ),
                principal_identity: ApplicationPrincipalIdentityRequirement::from_field(
                    select_field::<_, _, _, u64, _, _>(
                        StorageModel,
                        Principal,
                        PrincipalFacts,
                        "PrincipalIdentityField",
                    ),
                ),
            },
        )
    }
}

#[path = "schema/records.rs"]
mod storage_model;
