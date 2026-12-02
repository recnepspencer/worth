use worth_query_execution_query::facade::ports::InstalledPartitionedComputationInternalPort as _;
mod collection;
mod derived_relation;
mod feature;
mod managed_index;
mod producer;
mod reading;
pub use managed_index::WorthQueryManagedIndexProviderRegistration;
mod resource;

use worth_query_declaration::facade::application_operation::ApplicationMutationBinding;
use worth_query_declaration::facade::application_query::{
    ApplicationQueryBinding, ApplicationQueryMarkerIdentity,
};
use worth_query_declaration::facade::application_schema::{
    ApplicationInvariantExecutionPoint, ApplicationInvariantMarkerIdentity,
    ApplicationInvariantRef, ApplicationSchema, ApplicationSchemaMember,
};
use worth_query_installation::facade::{
    WorthQueryApplicationOperationInstallationDenial, WorthQueryInstalledApplicationContribution,
    WorthQueryInstalledApplicationMutationBinding, WorthQueryInstalledApplicationQueryBinding,
    WorthQueryInstalledApplicationSchema,
};

use super::super::application_entry::mutation::OperationHandler;
use super::super::application_invariant::WorthQueryApplicationInvariantRule;
use super::super::handler::PendingMutationHandlerRegistry;
use super::super::{
    WorthQueryApplicationInvariantFactories, WorthQueryApplicationInvariantSchemaResolver,
    WorthQueryPrimaryGraphInstallationDenial, WorthQueryPrimaryGraphInstallationDenialKind,
};
use super::conditional::PendingConditionalRegistry;
use super::producer::{
    PendingProducerRegistry, ProducerSourceBinding, ProducerSourceQuery, ProducerSourceValue,
};
use super::{WorthQueryApplicationConditionalBinding, WorthQueryApplicationProducerBinding};

/// Configuration access restricted to one contribution in the exact installed schema.
pub struct WorthQueryApplicationContributionSetup<'a, Schema>
where
    Schema: ApplicationSchema,
{
    installed_schema: &'a WorthQueryInstalledApplicationSchema<Schema>,
    contribution: WorthQueryInstalledApplicationContribution<'a>,
    handlers: &'a mut PendingMutationHandlerRegistry<Schema>,
    factories: &'a mut WorthQueryApplicationInvariantFactories<Schema>,
    producers: &'a mut PendingProducerRegistry<Schema>,
    conditionals: &'a mut PendingConditionalRegistry<Schema>,
    managed_indexes:
        &'a mut super::super::application_query::managed_index::ManagedIndexProviderCatalog<Schema>,
    readings: &'a mut super::super::ordinary_read::WorthQueryReadingTable,
    resources:
        &'a mut super::super::application_resource::installation::PendingResourceRegistry<Schema>,
}

impl<'a, Schema: ApplicationSchema> WorthQueryApplicationContributionSetup<'a, Schema> {
    pub(crate) fn new(
        installed_schema: &'a WorthQueryInstalledApplicationSchema<Schema>,
        contribution: WorthQueryInstalledApplicationContribution<'a>,
        handlers: &'a mut PendingMutationHandlerRegistry<Schema>,
        factories: &'a mut WorthQueryApplicationInvariantFactories<Schema>,
        producers: &'a mut PendingProducerRegistry<Schema>,
        conditionals: &'a mut PendingConditionalRegistry<Schema>,
        resources: &'a mut super::super::application_resource::installation::PendingResourceRegistry<Schema>,
        managed_indexes: &'a mut super::super::application_query::managed_index::ManagedIndexProviderCatalog<Schema>,
        readings: &'a mut super::super::ordinary_read::WorthQueryReadingTable,
    ) -> Self {
        Self {
            installed_schema,
            contribution,
            handlers,
            factories,
            producers,
            conditionals,
            resources,
            managed_indexes,
            readings,
        }
    }

    pub fn conditional<Binding>(
        &mut self,
        configuration: Binding::Configuration,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial>
    where
        Schema: 'static,
        Binding: WorthQueryApplicationConditionalBinding<Schema>,
    {
        self.conditionals.register::<Binding>(
            self.installed_schema,
            self.contribution.identity().as_str(),
            configuration,
        )
    }

    /// Installs a serial owner for a declared serial computation.
    ///
    /// ```compile_fail,E0271
    /// use worth_query_declaration::facade::{
    ///     application_program::{ApplicationFeature, ApplicationManagedComputation, PartitionedComputation},
    ///     application_schema::ApplicationSchema,
    /// };
    /// use worth_query_execution::facade::application_contribution::{
    ///     WorthQueryApplicationContributionSetup, WorthQueryManagedComputationOwner,
    /// };
    /// fn wrong_mode<S, F, C, O>(setup: &mut WorthQueryApplicationContributionSetup<'_, S>, owner: O)
    /// where
    ///     S: ApplicationSchema,
    ///     F: ApplicationFeature<S>,
    ///     C: ApplicationManagedComputation<S, F, Execution = PartitionedComputation>,
    ///     O: WorthQueryManagedComputationOwner<S, F, C>,
    /// {
    ///     let _ = setup.computation::<F, C, O>(owner);
    /// }
    /// ```
    pub fn computation<Feature, Computation, Owner>(
        &mut self,
        owner: Owner,
    ) -> Result<
        super::WorthQueryInstalledManagedComputation<Schema, Feature, Computation, Owner>,
        WorthQueryPrimaryGraphInstallationDenial,
    >
    where
        Feature: worth_query_declaration::facade::application_program::ApplicationFeature<Schema>,
        Computation:
            worth_query_declaration::facade::application_program::ApplicationManagedComputation<
                Schema,
                Feature,
                Execution = worth_query_declaration::facade::application_program::SerialComputation,
            >,
        Owner: super::WorthQueryManagedComputationOwner<Schema, Feature, Computation>,
    {
        self.handlers
            .record_computation_owner::<Feature, Computation>()?;
        Ok(super::WorthQueryInstalledManagedComputation::new(owner))
    }

    /// Installs the owner of a `DeterministicPartitioned` computation.
    pub fn partitioned_computation<Feature, Computation, Owner>(
        &mut self,
        owner: Owner,
    ) -> Result<
        super::WorthQueryInstalledPartitionedComputation<Schema, Feature, Computation, Owner>,
        WorthQueryPrimaryGraphInstallationDenial,
    >
    where
        Feature: worth_query_declaration::facade::application_program::ApplicationFeature<Schema>,
        Computation:
            worth_query_declaration::facade::application_program::ApplicationManagedComputation<
                Schema,
                Feature,
                Execution = worth_query_declaration::facade::application_program::PartitionedComputation,
            >,
        Owner: super::WorthQueryPartitionedComputationOwner<Schema, Feature, Computation>,
{
        self.handlers
            .record_computation_owner::<Feature, Computation>()?;
        let retention = if self.producers.retain_computation_of::<Owner::Operation>() {
            super::ComputationRetention::ProducerOperation
        } else {
            super::ComputationRetention::Unretained
        };
        Ok(super::WorthQueryInstalledPartitionedComputation::new(
            owner, retention,
        ))
    }

    fn require_owned_mutation<Binding>(
        &self,
    ) -> Result<
        WorthQueryInstalledApplicationMutationBinding<Schema, Binding>,
        WorthQueryPrimaryGraphInstallationDenial,
    >
    where
        Binding: ApplicationMutationBinding<Schema>,
    {
        let installed = self
            .installed_schema
            .installed_mutation_binding::<Binding>()
            .map_err(|error| binding_not_installed(Binding::IDENTITY, error))?;
        let operation_owned = self.contribution.members().any(|member| {
            matches!(member,
                ApplicationSchemaMember::ApplicationMutation { description }
                    if description.binding_identity().as_str() == installed.identity()
            )
        });
        if !operation_owned {
            return Err(member_denial(Binding::IDENTITY));
        }
        Ok(installed)
    }

    fn require_owned_query<Binding>(
        &self,
    ) -> Result<
        WorthQueryInstalledApplicationQueryBinding<Schema, Binding>,
        WorthQueryPrimaryGraphInstallationDenial,
    >
    where
        Binding: ApplicationQueryBinding<Schema>,
    {
        let installed = self
            .installed_schema
            .installed_query_binding::<Binding>()
            .map_err(|_| member_denial(Binding::IDENTITY))?;
        let query_owned = self.contribution.members().any(|member| {
            matches!(member,
                ApplicationSchemaMember::ApplicationQuery { definition }
                    if definition.query_type() == Binding::Query::QUERY_TYPE_NAME
            )
        });
        if !query_owned {
            return Err(member_denial(Binding::IDENTITY));
        }
        Ok(installed)
    }

    fn require_owned_invariant(
        &self,
        requirement: super::WorthQueryProducerInvariantRequirement,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        let installed = self
            .installed_schema
            .invariants()
            .descriptors()
            .any(|descriptor| {
                descriptor.identifier() == requirement.identifier()
                    && descriptor.major() == requirement.major()
                    && descriptor.minor() == requirement.minor()
                    && descriptor.execution_point() == requirement.execution_point()
            });
        let owned = self.contribution.members().any(|member| {
            matches!(member,
                ApplicationSchemaMember::ApplicationInvariant {
                    invariant,
                    major,
                    minor,
                    execution_point,
                    ..
                } if invariant == requirement.identifier()
                    && *major == requirement.major()
                    && *minor == requirement.minor()
                    && *execution_point == requirement.execution_point()
            )
        });
        if !installed || !owned {
            return Err(member_denial(requirement.identifier()));
        }
        Ok(())
    }

    pub fn handler<Binding, Handler>(
        &mut self,
        handler: Handler,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial>
    where
        Binding: ApplicationMutationBinding<Schema>,
        Handler: OperationHandler<Schema, Binding>,
    {
        let installed = self
            .installed_schema
            .installed_mutation_binding::<Binding>()
            .map_err(|error| binding_not_installed(Binding::IDENTITY, error))?;
        let owned = self.contribution.members().any(|member| {
            matches!(member,
                ApplicationSchemaMember::ApplicationMutation { description }
                    if description.binding_identity().as_str() == installed.identity()
            )
        });
        if !owned {
            return Err(member_denial(Binding::IDENTITY));
        }
        self.handlers.register(
            &self.installed_schema.binding_identity(),
            &installed,
            handler,
        )
    }

    /// Installs the schema-owned executable body. No host handler or values can
    /// replace it; program admission separately binds the same body revision.
    pub fn operation_body<Binding>(&mut self) -> Result<(), WorthQueryPrimaryGraphInstallationDenial>
    where
        Binding: ApplicationMutationBinding<Schema, Result = (),
            Denial = super::super::operation_body::WorthQueryOperationBodyDenial,
            Decision = super::super::operation_body::WorthQueryOperationBodyDecision<Schema,
                <<Binding as ApplicationMutationBinding<Schema>>::ScopeBinding as worth_query_declaration::facade::application_operation::ApplicationMutationScopeBinding<Schema>>::Scope>>,
{
        let installed = self.require_owned_mutation::<Binding>()?;
        let handler =
            super::super::operation_body::OperationBodyHandler::<Schema, Binding>::install(
                self.installed_schema,
                &installed,
            )?;
        self.handlers.register_body(
            &self.installed_schema.binding_identity(),
            &installed,
            handler,
        )
    }

    pub fn invariant<Invariant, Rule>(
        &mut self,
        reference: ApplicationInvariantRef<Schema, Invariant>,
        execution_point: ApplicationInvariantExecutionPoint,
        factory: impl for<'resolver> FnOnce(
                &WorthQueryApplicationInvariantSchemaResolver<'resolver, Schema>,
            ) -> Result<Rule, String>
            + Send
            + 'static,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial>
    where
        Invariant: ApplicationInvariantMarkerIdentity<Schema>,
        Rule: WorthQueryApplicationInvariantRule<Schema>,
    {
        let installed = self
            .installed_schema
            .installed_invariant(reference, execution_point)
            .ok_or_else(|| member_denial(reference.identifier()))?;
        let owned = self.contribution.members().any(|member| matches!(member,
            ApplicationSchemaMember::ApplicationInvariant { invariant, major, minor, execution_point: point, .. }
                if invariant == reference.identifier() && *major == reference.major()
                    && *minor == reference.minor() && *point == execution_point
        ));
        if !owned {
            return Err(member_denial(reference.identifier()));
        }
        self.factories.bind(&installed, factory)
    }
}

/// Keeps the installed schema's typed refusal, so a missing authorization
/// contract stays recognisable through every Home open wrapper.
fn binding_not_installed(
    binding: &str,
    cause: WorthQueryApplicationOperationInstallationDenial,
) -> WorthQueryPrimaryGraphInstallationDenial {
    WorthQueryPrimaryGraphInstallationDenial::new(
        WorthQueryPrimaryGraphInstallationDenialKind::BindingNotInstalled,
        format!("{binding}: {cause}"),
    )
    .with_operation_installation_cause(cause)
}

fn member_denial(subject: &str) -> WorthQueryPrimaryGraphInstallationDenial {
    WorthQueryPrimaryGraphInstallationDenial::new(
        WorthQueryPrimaryGraphInstallationDenialKind::ContributionMemberMismatch,
        subject,
    )
}
