use crate::equality_type_id::EqualityTypeId as TypeId;
use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;

mod feature;

use worth_query_installation::facade::ApplicationSchema;
use worth_query_installation::facade::WorthQueryPortableDomainPackage;

use super::super::{
    WorthQueryPrimaryGraphInstallationDenial,
    WorthQueryPrimaryGraphInstallationDenialKind as DenialKind,
};
use super::conditional::{
    validate_required_producer, DeclaredConditionalBinding, PendingConditionalRegistry,
};
use super::producer::{DeclaredProducerBinding, PendingProducerRegistry};
use super::{WorthQueryApplicationConditionalBinding, WorthQueryApplicationProducerBinding};

pub struct WorthQueryApplicationContributionContracts<'schema, Schema> {
    declaration: &'schema worth_query_declaration::facade::application_schema::ErasedApplicationSchemaDeclaration,
    owner: String,
    producers: BTreeMap<String, DeclaredProducerBinding>,
    conditionals: BTreeMap<String, DeclaredConditionalBinding>,
    marker: PhantomData<fn() -> Schema>,
}

impl<'schema, Schema> WorthQueryApplicationContributionContracts<'schema, Schema>
where
    Schema: ApplicationSchema,
{
    pub(crate) fn for_contribution(
        owner: &str,
        declaration: &'schema worth_query_declaration::facade::application_schema::ErasedApplicationSchemaDeclaration,
    ) -> Self {
        Self {
            owner: owner.to_owned(),
            declaration,
            producers: BTreeMap::new(),
            conditionals: BTreeMap::new(),
            marker: PhantomData,
        }
    }

    pub fn conditional<Binding>(
        &mut self,
    ) -> Result<&mut Self, WorthQueryPrimaryGraphInstallationDenial>
    where
        Schema: 'static,
        Binding: WorthQueryApplicationConditionalBinding<Schema>,
    {
        self.conditional_with_requirements::<Binding>(
            Binding::REQUIRED_PRODUCERS
                .iter()
                .map(|identity| (*identity).to_owned())
                .collect(),
        )
    }

    fn conditional_with_requirements<Binding>(
        &mut self,
        required_producers: Vec<String>,
    ) -> Result<&mut Self, WorthQueryPrimaryGraphInstallationDenial>
    where
        Schema: 'static,
        Binding: WorthQueryApplicationConditionalBinding<Schema>,
    {
        if self.conditionals.contains_key(Binding::IDENTITY) {
            return Err(denial(
                DenialKind::DuplicateConditionalBinding,
                Binding::IDENTITY,
            ));
        }
        self.conditionals.insert(
            Binding::IDENTITY.to_owned(),
            DeclaredConditionalBinding {
                owner: self.owner.clone(),
                contract: Binding::package_contract(self.declaration)?,
                required_producers,
                binding_type: TypeId::of::<Binding>(),
                operation_type: TypeId::of::<Binding::Operation>(),
                installed_type: TypeId::of::<Binding::Installed>(),
            },
        );
        Ok(self)
    }

    pub fn producer<Binding>(
        &mut self,
    ) -> Result<&mut Self, WorthQueryPrimaryGraphInstallationDenial>
    where
        Binding: WorthQueryApplicationProducerBinding<Schema>,
    {
        if self.producers.contains_key(Binding::IDENTITY) {
            return Err(denial(
                DenialKind::DuplicateProducerBinding,
                Binding::IDENTITY,
            ));
        }
        let declared = DeclaredProducerBinding::of::<Schema, Binding>(&self.owner);
        if declared
            .input_capture
            .as_ref()
            .is_some_and(|capture| !capture.validate::<Schema, Binding>())
        {
            return Err(denial(
                DenialKind::ProducerBindingMeaningMismatch,
                Binding::IDENTITY,
            ));
        }
        // Validate declared field meaning before any contribution configures or seeds.
        if let Some(field) = declared.output_equivalence.as_ref() {
            field.declare(self.declaration).map_err(|cause| {
                denial(DenialKind::ProducerBindingMeaningMismatch, cause.detail)
            })?;
        }
        self.producers
            .insert(Binding::IDENTITY.to_owned(), declared);
        Ok(self)
    }

    pub(crate) fn append_to(
        self,
        destination: &mut WorthQueryApplicationContractCatalog<Schema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        for (identity, binding) in self.producers {
            if destination
                .producers
                .insert(identity.clone(), binding)
                .is_some()
            {
                return Err(denial(DenialKind::DuplicateProducerBinding, identity));
            }
        }
        for (identity, binding) in self.conditionals {
            if destination
                .conditionals
                .insert(identity.clone(), binding)
                .is_some()
            {
                return Err(denial(DenialKind::DuplicateConditionalBinding, identity));
            }
        }
        Ok(())
    }
}

#[doc(hidden)]
pub struct WorthQueryApplicationContractCatalog<Schema> {
    producers: BTreeMap<String, DeclaredProducerBinding>,
    conditionals: BTreeMap<String, DeclaredConditionalBinding>,
    marker: PhantomData<fn() -> Schema>,
}

impl<Schema> Default for WorthQueryApplicationContractCatalog<Schema> {
    fn default() -> Self {
        Self {
            producers: BTreeMap::new(),
            conditionals: BTreeMap::new(),
            marker: PhantomData,
        }
    }
}

impl<Schema> WorthQueryApplicationContractCatalog<Schema>
where
    Schema: ApplicationSchema,
{
    pub(crate) fn validate(&self) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        let mut family_types = BTreeMap::new();
        let mut families: BTreeMap<
            (&str, &str),
            (
                &[super::WorthQueryProducerApplicability],
                BTreeSet<super::WorthQueryProducerApplicability>,
            ),
        > = BTreeMap::new();
        let mut settlement_cases = BTreeSet::new();
        for binding in self.producers.values() {
            validate_identity(&binding.identity)?;
            validate_identity(&binding.source_selector)?;
            validate_identity(&binding.output_family)?;
            let prior_family_type =
                family_types.insert(&binding.output_family, binding.output_family_type);
            if prior_family_type.is_some_and(|prior| prior != binding.output_family_type) {
                return Err(denial(
                    DenialKind::ProducerBindingMeaningMismatch,
                    &binding.output_family,
                ));
            }
            validate_identity(&binding.output_role)?;
            validate_identity(&binding.provider_identity)?;
            validate_identity(&binding.reuse_policy)?;
            if binding.applicability.is_empty()
                || binding.supported.is_empty()
                || (binding.output_role_descriptors.is_empty()
                    && binding.output_role_families.is_empty())
                || !producer_output_role_is_declared(binding)
            {
                return Err(denial(
                    DenialKind::ProducerBindingMeaningMismatch,
                    &binding.identity,
                ));
            }
            let mut roles = BTreeSet::new();
            for role in &binding.output_role_descriptors {
                validate_identity(role.name())?;
                if !roles.insert(role.name()) {
                    return Err(denial(
                        DenialKind::ProducerBindingMeaningMismatch,
                        &binding.output_family,
                    ));
                }
            }
            let mut role_families = BTreeSet::new();
            for role_family in &binding.output_role_families {
                validate_identity(role_family.prefix())?;
                validate_identity(role_family.entity())?;
                if role_family.postures().is_empty() || !role_families.insert(*role_family) {
                    return Err(denial(
                        DenialKind::ProducerBindingMeaningMismatch,
                        &binding.output_family,
                    ));
                }
            }
            let supported_set = binding.supported.iter().copied().collect::<BTreeSet<_>>();
            if supported_set.len() != binding.supported.len() {
                return Err(denial(
                    DenialKind::ProducerBindingMeaningMismatch,
                    &binding.output_family,
                ));
            }
            let family = families
                .entry((&binding.output_family, &binding.output_role))
                .or_insert((&binding.supported, BTreeSet::new()));
            if family.0.iter().copied().collect::<BTreeSet<_>>() != supported_set {
                return Err(denial(
                    DenialKind::ProducerBindingMeaningMismatch,
                    &binding.output_family,
                ));
            }
            for requirement in &binding.required_invariants {
                validate_identity(requirement.identifier())?;
            }
            for applicability in &binding.applicability {
                if !binding.supported.contains(applicability) {
                    return Err(denial(
                        DenialKind::ProducerBindingMeaningMismatch,
                        &binding.identity,
                    ));
                }
                if (binding.fresh_evaluation
                    && !settlement_cases.insert((&binding.output_family, *applicability)))
                    || (!binding.merge_only && !family.1.insert(*applicability))
                {
                    return Err(denial(
                        DenialKind::AmbiguousApplicableProducer,
                        &binding.output_family,
                    ));
                }
            }
        }
        for ((family, role), (supported, installed)) in families {
            if supported.iter().any(|case| !installed.contains(case)) {
                return Err(denial(
                    DenialKind::MissingApplicableProducer,
                    format!("{family}/{role}"),
                ));
            }
        }
        for (identity, conditional) in &self.conditionals {
            validate_identity(identity)?;
            validate_identity(conditional.contract.node_identity())?;
            if let Some(stage) = conditional.contract.target().stage_identity() {
                validate_identity(stage)?;
            }
            for producer in &conditional.required_producers {
                validate_required_producer(
                    producer,
                    &conditional.owner,
                    self.producers
                        .get(producer)
                        .map(|binding| binding.owner.as_str()),
                )?;
            }
        }
        Ok(())
    }

    pub(crate) fn seal_readiness(
        &self,
        installed: &worth_query_installation::facade::WorthQueryInstalledApplicationSchema<Schema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        for binding in self.conditionals.values() {
            binding.contract.seal(installed)?;
        }
        Ok(())
    }

    pub(crate) fn compose_package(
        &self,
        mut package: WorthQueryPortableDomainPackage,
    ) -> WorthQueryPortableDomainPackage {
        // Only components generated by this catalog share emission. Full
        // domain meaning and full portable binding have independent equality;
        // targets, types and producer associations remain on every declaration.
        // Never seed these collections from the incoming package: explicit
        // duplicates and all conflicting meaning still reach its validator.
        let mut domains = Vec::new();
        let mut bindings = BTreeSet::new();
        for binding in self.conditionals.values() {
            let domain = binding.contract.domain_operation();
            if !domains.contains(&domain) {
                domains.push(domain);
                package = package.domain_operation(domain.clone());
            }
            let operation = binding.contract.operation_binding();
            if bindings.insert(operation) {
                package = package.conditional_application_operation_erased(operation.clone());
            }
        }
        package
    }

    pub(crate) fn into_pending(
        self,
    ) -> (
        PendingProducerRegistry<Schema>,
        PendingConditionalRegistry<Schema>,
    )
    where
        Schema: 'static,
    {
        (
            PendingProducerRegistry::new(self.producers),
            PendingConditionalRegistry::new(self.conditionals),
        )
    }
}

/// A producer's readiness output is a fixed role every commit binds. The
/// output-role type makes any other producer fail to compile; this check
/// guards the erased declaration.
fn producer_output_role_is_declared(binding: &DeclaredProducerBinding) -> bool {
    binding
        .output_role_descriptors
        .iter()
        .any(|role| role.name() == binding.output_role && !role.cardinality().admits_absence())
}

fn validate_identity(identity: &str) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    if identity.is_empty()
        || identity.trim() != identity
        || identity.chars().any(char::is_whitespace)
    {
        Err(denial(DenialKind::ProducerBindingMeaningMismatch, identity))
    } else {
        Ok(())
    }
}

fn denial(
    kind: DenialKind,
    subject: impl Into<String>,
) -> WorthQueryPrimaryGraphInstallationDenial {
    WorthQueryPrimaryGraphInstallationDenial::new(kind, subject)
}

mod court_doors_for_test;
#[cfg(test)]
mod package_composition_tests;
