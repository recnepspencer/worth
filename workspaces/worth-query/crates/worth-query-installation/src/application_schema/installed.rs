use std::marker::PhantomData;
use std::sync::Arc;

mod adapter_identity_reuse;
mod binding_members;
mod codec_correspondence;
pub(crate) use binding_members::InstalledBindingMembers;
mod construction;
mod inbound;
mod view;
pub use view::InstalledSchemaView;

use super::contribution::WorthQueryInstalledApplicationContributionCatalog;
use super::invariant::{
    resolve_installed_invariant, WorthQueryInstalledApplicationInvariant,
    WorthQueryInstalledApplicationInvariantCatalog,
};
use super::native_contract::WorthQueryInstalledApplicationSchemaContractCatalog;
use super::value_binding::WorthQueryInstalledApplicationValueBindingCatalog;
use crate::application_ability::{
    WorthQueryAbilityInstallationDenial, WorthQueryAbilityInstallationDenialKind,
    WorthQueryInstalledAbility,
};
use crate::application_capability::{
    ApplicationCapabilityRegistry, WorthQueryInstalledApplicationCapability,
};
use crate::application_operation::{
    binding::WorthQueryInstalledApplicationMutationCatalog, ApplicationAuthorizationPolicyRegistry,
    WorthQueryApplicationOperationInstallationDenial, WorthQueryInstalledAbilityRequirement,
    WorthQueryInstalledApplicationOperation,
};
use crate::application_query::{
    binding::WorthQueryInstalledApplicationQueryCatalog,
    WorthQueryApplicationQueryInstallationDenial, WorthQueryInstalledApplicationQuery,
};
use crate::canonical_work::WorthQueryCanonicalWorkEvidence;
use crate::installed_index::WorthQueryInstalledPackageAuthority;
use crate::package::WorthQueryPortableDomainPackageIdentity;
use crate::package::{
    WorthQueryPortableApplicationOperationContractRecord,
    WorthQueryPortableNativeAspectContractRecord,
};
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_query_declaration::facade::application_operation::ApplicationMutationBindingDescriptor;
use worth_query_declaration::facade::application_schema::{
    ApplicationAbilityRef, ApplicationEntityRef, ApplicationOperationMarkerIdentity,
    ApplicationOperationRef, ApplicationSchema, ApplicationSchemaAuthoringContext,
    ApplicationSchemaBindingIdentity, ApplicationSchemaMember, ApplicationSchemaMemberProvenance,
    ApplicationStructuredValueBinding, ErasedApplicationSchemaDeclaration,
    TypedEffectIntentBuilder, TypedOperationBuilder, TypedReadDeclarationBuilder,
};

/// Opaque proof that one typed schema declaration belongs to an exact
/// installed package, runtime, and generation.
pub struct WorthQueryInstalledApplicationSchema<Schema> {
    pub(crate) identity_budget: worth_foundational::facade::CanonicalDigestWorkBudget,
    pub(crate) operation_catalog: Arc<crate::application_operation::InstalledOperationCatalog>,
    pub(crate) installed_operations: crate::application_operation::InstalledOperationReuse,
    pub(crate) mutation_bindings:
        crate::application_operation::binding::InstalledMutationBindingReuse,
    pub(crate) query_bindings: crate::application_query::InstalledQueryBindingReuse,
    pub(crate) adapter_identities: adapter_identity_reuse::InstalledAdapterIdentityReuse,
    pub(crate) package_authority: WorthQueryInstalledPackageAuthority,
    pub(crate) schema_name: String,
    pub(crate) schema_identity: CanonicalDigestId,
    pub(crate) schema: ErasedApplicationSchemaDeclaration,
    owner_declared: bool,
    pub(crate) member_provenance: ApplicationSchemaMemberProvenance,
    pub(crate) capability_registry: ApplicationCapabilityRegistry,
    authorization_policy_registry: ApplicationAuthorizationPolicyRegistry,
    value_binding_catalog: WorthQueryInstalledApplicationValueBindingCatalog,
    name_scheme_catalog: crate::naming::InstalledNameSchemeCatalog,
    native_contract_catalog: Arc<WorthQueryInstalledApplicationSchemaContractCatalog>,
    portable_native_contracts: Arc<Vec<WorthQueryPortableNativeAspectContractRecord>>,
    portable_operation_contracts: Arc<Vec<WorthQueryPortableApplicationOperationContractRecord>>,
    installation_canonical_work: WorthQueryCanonicalWorkEvidence,
    pub(crate) query_catalog: WorthQueryInstalledApplicationQueryCatalog,
    pub(crate) mutation_catalog: WorthQueryInstalledApplicationMutationCatalog,
    pub(crate) resource_catalog:
        crate::application_resource::WorthQueryInstalledApplicationResourceCatalog,
    invariant_catalog: WorthQueryInstalledApplicationInvariantCatalog,
    _schema: PhantomData<fn() -> Schema>,
}

impl<Schema> std::fmt::Debug for WorthQueryInstalledApplicationSchema<Schema> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorthQueryInstalledApplicationSchema")
            .field("owner", &self.package_authority.owner())
            .field("schema_name", &self.schema_name)
            .field("schema_identity", &self.schema_identity)
            .finish_non_exhaustive()
    }
}

impl<Schema> WorthQueryInstalledApplicationSchema<Schema>
where
    Schema: ApplicationSchema,
{
    fn authoring_context(&self) -> ApplicationSchemaAuthoringContext {
        ApplicationSchemaAuthoringContext::from_installed_declaration(
            self.binding_identity(),
            &self.schema,
            &self.member_provenance,
        )
    }

    pub fn owner(&self) -> &str {
        self.package_authority.owner()
    }

    pub fn schema_name(&self) -> &str {
        &self.schema_name
    }

    pub fn package_identity(&self) -> &WorthQueryPortableDomainPackageIdentity {
        self.package_authority.package_identity()
    }

    pub fn binding_identity(&self) -> ApplicationSchemaBindingIdentity {
        ApplicationSchemaBindingIdentity::from_installed_parts(
            self.package_authority.runtime_ordinal,
            self.package_authority.generation.ordinal(),
            *self.package_authority.package_identity.digest(),
            self.schema_identity,
        )
    }

    /// Returns the descriptive schema meaning retained by this installed proof.
    ///
    /// The declaration itself carries no installation authority. Callers must
    /// retain this handle when an operation requires proof of the installed
    /// runtime and generation.
    pub fn installed_declaration(&self) -> &ErasedApplicationSchemaDeclaration {
        &self.schema
    }

    #[doc(hidden)]
    pub fn installed_entity_marker_type(&self, entity: &str) -> Option<std::any::TypeId> {
        self.member_provenance.entity_marker_type(entity)
    }

    pub fn invariants(&self) -> &WorthQueryInstalledApplicationInvariantCatalog {
        &self.invariant_catalog
    }

    pub fn installed_invariant<Invariant>(
        &self,
        reference: worth_query_declaration::facade::application_schema::ApplicationInvariantRef<
            Schema,
            Invariant,
        >,
        execution_point: worth_query_declaration::facade::application_schema::ApplicationInvariantExecutionPoint,
    ) -> Option<WorthQueryInstalledApplicationInvariant<Schema, Invariant>>
    where
        Invariant:
            worth_query_declaration::facade::application_schema::ApplicationInvariantMarkerIdentity<
                Schema,
            >,
    {
        resolve_installed_invariant(
            &self.invariant_catalog,
            self.binding_identity(),
            reference,
            execution_point,
        )
    }

    /// Returns descriptive contribution ownership resolved against this exact
    /// installed declaration.
    pub fn contributions(&self) -> WorthQueryInstalledApplicationContributionCatalog<'_> {
        WorthQueryInstalledApplicationContributionCatalog::from_installed_declaration(&self.schema)
    }

    pub fn native_contracts(&self) -> &WorthQueryInstalledApplicationSchemaContractCatalog {
        self.native_contract_catalog.as_ref()
    }

    /// Validated persistent name scheme catalog lowered at installation.
    pub fn name_schemes(&self) -> &crate::naming::InstalledNameSchemeCatalog {
        &self.name_scheme_catalog
    }

    /// Returns the exact mutation-binding inventory retained at installation.
    #[doc(hidden)]
    pub fn installed_mutation_binding_inventory(
        &self,
    ) -> impl ExactSizeIterator<Item = &ApplicationMutationBindingDescriptor> {
        self.mutation_catalog.descriptors()
    }

    /// The installed descriptor of one mutation binding, by its identity.
    #[doc(hidden)]
    pub fn installed_mutation_binding_descriptor(
        &self,
        identity: &str,
    ) -> Option<&ApplicationMutationBindingDescriptor> {
        self.mutation_catalog.descriptor(identity)
    }

    pub(crate) fn retain_native_contracts(
        &self,
    ) -> Arc<WorthQueryInstalledApplicationSchemaContractCatalog> {
        Arc::clone(&self.native_contract_catalog)
    }

    /// Descriptive bindings available for fresh typed query admission.
    pub fn installed_query_binding_inventory(
        &self,
    ) -> impl ExactSizeIterator<Item = &worth_query_declaration::facade::application_query::ApplicationQueryBindingDescriptor>{
        self.query_catalog.descriptors()
    }

    pub(crate) fn portable_native_contracts(
        &self,
    ) -> &[WorthQueryPortableNativeAspectContractRecord] {
        self.portable_native_contracts.as_ref()
    }

    /// Every installed ability policy on `scope_entity`, in ability order.
    pub fn installed_ability_requirements_on<'a>(
        &'a self,
        scope_entity: &'a str,
    ) -> impl Iterator<Item = &'a WorthQueryInstalledAbilityRequirement> + 'a {
        self.authorization_policy_registry
            .values()
            .filter_map(move |policies| policies.get(scope_entity))
    }

    pub fn installed_ability_requirement(
        &self,
        ability: &str,
        scope_entity: &str,
    ) -> Option<&WorthQueryInstalledAbilityRequirement> {
        self.authorization_policy_registry
            .get(ability)
            .and_then(|policies| policies.get(scope_entity))
    }

    pub const fn installation_canonical_work(&self) -> WorthQueryCanonicalWorkEvidence {
        self.installation_canonical_work
    }

    pub fn query<Entity>(
        &self,
        entity: ApplicationEntityRef<Schema, Entity>,
    ) -> TypedReadDeclarationBuilder<Schema, Entity> {
        TypedReadDeclarationBuilder::new(entity).with_installed_context(self.authoring_context())
    }

    pub fn operation<Operation, Input>(
        &self,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
    ) -> TypedOperationBuilder<Schema, Operation, Input>
    where
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: 'static,
    {
        TypedOperationBuilder::new(operation).with_installed_context(self.authoring_context())
    }

    pub fn effects<Operation, Input>(
        &self,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
    ) -> TypedEffectIntentBuilder<Schema, Operation, Input>
    where
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: 'static,
    {
        TypedEffectIntentBuilder::new(operation).with_installed_context(self.authoring_context())
    }

    pub fn ability<Ability, Scope>(
        &self,
        ability: ApplicationAbilityRef<Schema, Ability, Scope>,
    ) -> Result<
        WorthQueryInstalledAbility<Schema, Ability, Scope>,
        WorthQueryAbilityInstallationDenial,
    > {
        let installed = self
            .schema
            .members()
            .iter()
            .find(|member| {
                matches!(
                    member,
                    ApplicationSchemaMember::Ability {
                        ability: installed,
                        ..
                    } if installed == ability.name()
                )
            })
            .ok_or_else(|| {
                WorthQueryAbilityInstallationDenial::new(
                    WorthQueryAbilityInstallationDenialKind::AbilityNotInstalled,
                    ability.name(),
                )
            })?;
        let ApplicationSchemaMember::Ability {
            ability: installed_name,
            scope_entity,
        } = installed
        else {
            unreachable!("ability lookup returned a non-ability member")
        };
        if installed_name != ability.name() || scope_entity != ability.scope() {
            return Err(WorthQueryAbilityInstallationDenial::new(
                WorthQueryAbilityInstallationDenialKind::AbilityMeaningChanged,
                ability.name(),
            ));
        }
        Ok(WorthQueryInstalledAbility::from_installed_schema(
            self,
            installed_name,
            scope_entity,
        ))
    }

    pub fn installed_operation<Operation, Input>(
        &self,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
    ) -> Result<
        WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
        WorthQueryApplicationOperationInstallationDenial,
    >
    where
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: 'static,
    {
        WorthQueryInstalledApplicationOperation::from_installed_schema(self, operation.name())
    }

    #[doc(hidden)]
    pub fn installed_operation_for_capability<Capability, Operation, Input>(
        &self,
        capability: &WorthQueryInstalledApplicationCapability<Schema, Capability, Operation, Input>,
    ) -> Result<
        crate::application_operation::WorthQueryInstalledApplicationOperationGraphAuthority<
            Schema,
            Operation,
            Input,
        >,
        WorthQueryApplicationOperationInstallationDenial,
    >
    where
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: 'static,
    {
        WorthQueryInstalledApplicationOperation::graph_authority_from_installed_schema(
            self, capability,
        )
    }

    pub fn validate_installed_query<Query, Parameters, QueryResult, Scope>(
        &self,
        query: &WorthQueryInstalledApplicationQuery<Schema, Query, Parameters, QueryResult, Scope>,
    ) -> Result<(), WorthQueryApplicationQueryInstallationDenial> {
        let expected = self.binding_identity();
        let actual = query.binding_identity();
        let kind = if actual.runtime_ordinal() != expected.runtime_ordinal() {
            Some(
                crate::application_query::WorthQueryApplicationQueryInstallationDenialKind::ForeignRuntime,
            )
        } else if actual.generation() != expected.generation() {
            Some(
                crate::application_query::WorthQueryApplicationQueryInstallationDenialKind::StaleGeneration,
            )
        } else if actual.package_identity() != expected.package_identity() {
            Some(
                crate::application_query::WorthQueryApplicationQueryInstallationDenialKind::PackageIdentityChanged,
            )
        } else if actual.schema_identity() != expected.schema_identity() {
            Some(
                crate::application_query::WorthQueryApplicationQueryInstallationDenialKind::SchemaMeaningChanged,
            )
        } else {
            None
        };
        if let Some(kind) = kind {
            return Err(WorthQueryApplicationQueryInstallationDenial::new(
                kind,
                query.name(),
            ));
        }
        if !query.authority_matches(&self.package_authority) {
            return Err(WorthQueryApplicationQueryInstallationDenial::new(
                crate::application_query::WorthQueryApplicationQueryInstallationDenialKind::AuthorityMismatch,
                query.name(),
            ));
        }
        Ok(())
    }
}
