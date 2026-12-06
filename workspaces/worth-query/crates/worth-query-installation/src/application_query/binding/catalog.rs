use std::{collections::BTreeMap, num::NonZeroUsize, sync::Arc};

use worth_query_declaration::facade::{
    application_query::ApplicationQueryBindingDescriptor,
    application_schema::{ApplicationSchema, ApplicationSchemaMember},
};

use crate::{
    application_query::{
        WorthQueryApplicationQueryInstallationDenial,
        WorthQueryApplicationQueryInstallationDenialKind as DenialKind,
    },
    application_schema::{InstalledBindingMembers, WorthQueryInstalledApplicationSchema},
};

use super::{
    ApplicationQueryBindingKey, WorthQueryCompiledApplicationQuery,
    WorthQueryCompiledApplicationQueryBinding, WorthQueryInstalledApplicationQueryLimits,
};

mod certification_catalog;
use certification_catalog::CertificationQueryCatalog;
mod query_compilation;
use query_compilation::compile_queries;

#[derive(Default)]
pub(crate) struct WorthQueryInstalledApplicationQueryCatalog {
    certification: CertificationQueryCatalog,
    bindings: BTreeMap<String, Arc<WorthQueryCompiledApplicationQueryBinding>>,
    histories:
        BTreeMap<String, Arc<crate::application_query::history::CompiledApplicationHistoryQuery>>,
    managed_indexes:
        BTreeMap<String, Arc<crate::application_query::managed_index::CompiledManagedIndex>>,
}

pub(crate) enum AdmittedQueryCatalogStop<E> {
    Admission(E),
    AccountingOverflow,
}

impl WorthQueryInstalledApplicationQueryCatalog {
    pub(in crate::application_query) fn managed_index_lookup_work(
        &self,
        name: &str,
    ) -> Option<u64> {
        self.managed_indexes
            .len()
            .checked_add(1)?
            .checked_mul(name.len().checked_add(1)?)?
            .try_into()
            .ok()
    }
    pub(crate) fn get_managed_index(
        &self,
        name: &str,
    ) -> Option<Arc<crate::application_query::managed_index::CompiledManagedIndex>> {
        self.managed_indexes.get(name).map(Arc::clone)
    }
    pub(crate) fn get_history(
        &self,
        identity: &str,
    ) -> Option<Arc<crate::application_query::history::CompiledApplicationHistoryQuery>> {
        self.histories.get(identity).map(Arc::clone)
    }
    pub(crate) fn descriptors(
        &self,
    ) -> impl ExactSizeIterator<Item = &ApplicationQueryBindingDescriptor> {
        self.bindings.values().map(|binding| binding.descriptor())
    }

    pub(crate) fn query_identity_by_name(
        &self,
        name: &str,
    ) -> Option<&crate::application_query::WorthQueryInstalledApplicationQueryIdentity> {
        self.bindings
            .values()
            .find(|binding| binding.descriptor().query_name() == name)
            .map(|binding| binding.query_identity())
    }

    pub(crate) fn get_query_for_test(
        &self,
        key: &ApplicationQueryBindingKey,
    ) -> Option<Arc<WorthQueryCompiledApplicationQuery>> {
        self.certification.get_query_for_test(key)
    }

    pub(crate) fn get_query_by_name_for_test(
        &self,
        name: &str,
    ) -> Option<Arc<WorthQueryCompiledApplicationQuery>> {
        self.certification.get_query_by_name_for_test(name)
    }

    #[cfg(test)]
    pub(crate) fn certification_maps_are_initialized(&self) -> bool {
        self.certification.is_initialized()
    }

    pub(crate) fn get_binding(
        &self,
        identity: &str,
    ) -> Option<Arc<WorthQueryCompiledApplicationQueryBinding>> {
        self.bindings.get(identity).map(Arc::clone)
    }

    pub(crate) fn get_binding_admitted<E>(
        &self,
        identity: &str,
        prepare: &mut impl FnMut(u64, u64) -> Result<(), E>,
    ) -> Result<Option<Arc<WorthQueryCompiledApplicationQueryBinding>>, AdmittedQueryCatalogStop<E>>
    {
        // A selected std BTree descent visits at most eleven keys per node.
        // Each comparison reads at most the selected key and its terminator.
        let per_key = identity
            .len()
            .checked_add(1)
            .ok_or(AdmittedQueryCatalogStop::AccountingOverflow)?;
        let count = self.bindings.len();
        let levels = usize::BITS.saturating_sub(count.max(1).leading_zeros()) as usize;
        let comparisons = count
            .min(11)
            .checked_mul(levels)
            .ok_or(AdmittedQueryCatalogStop::AccountingOverflow)?;
        let work = comparisons
            .checked_mul(per_key)
            .and_then(|n| n.checked_add(1))
            .and_then(|n| n.checked_add(1))
            .and_then(|n| u64::try_from(n).ok())
            .ok_or(AdmittedQueryCatalogStop::AccountingOverflow)?;
        prepare(work, 0).map_err(AdmittedQueryCatalogStop::Admission)?;
        Ok(self.get_binding(identity))
    }
}

pub(crate) fn compile_application_query_catalog<Schema>(
    schema: &WorthQueryInstalledApplicationSchema<Schema>,
    members: &InstalledBindingMembers<'_>,
) -> Result<WorthQueryInstalledApplicationQueryCatalog, WorthQueryApplicationQueryInstallationDenial>
where
    Schema: ApplicationSchema,
{
    let (queries, queries_by_name) = compile_queries(schema)?;
    let mut bindings = BTreeMap::new();
    for descriptor in schema.member_provenance.query_bindings() {
        validate_binding_identity(descriptor)?;
        let query = require_exact_query(descriptor, &queries, &queries_by_name)?;
        validate_scope_field(schema, members, descriptor)?;
        validate_principal_binding(schema, members, descriptor)?;
        let limits = install_limits(descriptor)?;
        let compiled = Arc::new(WorthQueryCompiledApplicationQueryBinding::new(
            descriptor.clone(),
            query,
            limits,
        ));
        if let Some(existing) = bindings.insert(descriptor.identity().to_owned(), compiled) {
            let kind = if existing.descriptor() == descriptor {
                DenialKind::BindingIdentityCollision
            } else {
                DenialKind::BindingMeaningChanged
            };
            return Err(denial(kind, descriptor.identity()));
        }
    }
    let inspection = crate::application_query::inspection::validate(schema, &bindings)?;
    for definition in &inspection {
        let name = definition.parts().binding.parts().binding.as_str();
        let binding = bindings
            .get_mut(name)
            .expect("the complete roster was validated");
        let meaning = crate::application_query::inspection::CompiledInspectionMeaning::compile(
            schema, binding, definition,
        )?;
        Arc::get_mut(binding)
            .expect("unpublished catalog uniquely owns each binding")
            .finish_inspection(meaning);
    }
    let managed_indexes = crate::application_query::managed_index::compile(schema, &bindings)?;
    Ok(WorthQueryInstalledApplicationQueryCatalog {
        histories: crate::application_query::history::compile(schema, &bindings)?,
        certification: CertificationQueryCatalog::new(queries.into_values().collect()),
        bindings,
        managed_indexes,
    })
}

fn require_exact_query(
    descriptor: &ApplicationQueryBindingDescriptor,
    queries: &BTreeMap<ApplicationQueryBindingKey, Arc<WorthQueryCompiledApplicationQuery>>,
    names: &BTreeMap<String, Arc<WorthQueryCompiledApplicationQuery>>,
) -> Result<Arc<WorthQueryCompiledApplicationQuery>, WorthQueryApplicationQueryInstallationDenial> {
    let key = ApplicationQueryBindingKey::from_binding(descriptor);
    if let Some(query) = queries.get(&key) {
        return Ok(Arc::clone(query));
    }
    let kind = if names.contains_key(descriptor.query_name()) {
        DenialKind::BindingQueryMeaningChanged
    } else {
        DenialKind::BindingQueryNotInstalled
    };
    Err(denial(kind, descriptor.identity()))
}

fn validate_binding_identity(
    descriptor: &ApplicationQueryBindingDescriptor,
) -> Result<(), WorthQueryApplicationQueryInstallationDenial> {
    let valid =
        |identity: &str| worth_foundational_identities::facade::is_valid_identifier_text(identity);
    if !valid(descriptor.identity()) || !valid(descriptor.input_identity().as_str()) {
        return Err(denial(
            DenialKind::InvalidBindingIdentity,
            descriptor.identity(),
        ));
    }
    Ok(())
}

fn validate_scope_field<Schema>(
    schema: &WorthQueryInstalledApplicationSchema<Schema>,
    members: &InstalledBindingMembers<'_>,
    descriptor: &ApplicationQueryBindingDescriptor,
) -> Result<(), WorthQueryApplicationQueryInstallationDenial>
where
    Schema: ApplicationSchema,
{
    let recipe = descriptor.scope().field();
    let exact_member = members
        .fields(
            recipe.locus().entity(),
            recipe.locus().aspect(),
            recipe.locus().field(),
        )
        .iter()
        .any(|member| {
            let ApplicationSchemaMember::Field {
                entity,
                aspect,
                field,
                scalar_family,
                value_type,
                unit,
                frame,
                equality_queryable,
                ..
            } = member
            else {
                return false;
            };
            recipe.locus().entity() == entity
                && recipe.locus().aspect() == aspect
                && recipe.locus().field() == field
                && recipe.scalar_family() == *scalar_family
                && recipe.binding_identity().as_str() == value_type
                && recipe.unit().map(|value| value.as_str()) == unit.as_deref()
                && recipe.frame().map(|value| value.as_str()) == frame.as_deref()
                && *equality_queryable
        });
    let exact_binding = schema
        .value_bindings()
        .field(
            recipe.locus().entity(),
            recipe.locus().aspect(),
            recipe.locus().field(),
        )
        .is_some_and(|binding| {
            binding.identity() == recipe.binding_identity()
                && binding.binding_type() == recipe.binding_type()
                && binding.value_type() == recipe.value_type()
        });
    if recipe.locus().owner_kind().is_entity() && exact_member && exact_binding {
        Ok(())
    } else {
        Err(denial(
            DenialKind::BindingScopeMeaningChanged,
            descriptor.identity(),
        ))
    }
}

fn validate_principal_binding<Schema>(
    schema: &WorthQueryInstalledApplicationSchema<Schema>,
    members: &InstalledBindingMembers<'_>,
    descriptor: &ApplicationQueryBindingDescriptor,
) -> Result<(), WorthQueryApplicationQueryInstallationDenial>
where
    Schema: ApplicationSchema,
{
    let contract = descriptor.principal();
    let exact = members.principals(contract.name()).iter().any(|member| {
        matches!(
            member,
            ApplicationSchemaMember::PrincipalBinding {
                binding, mapping_entity, identity_aspect, identity_field, status_aspect,
                status_field, target_relation, principal_entity, principal_identity_aspect,
                principal_identity_field, principal_identity_scalar_family,
                principal_identity_value_type, global_source,
            } if binding == contract.name()
                && global_source.as_deref() == contract.global_source()
                && mapping_entity == contract.mapping_entity()
                && identity_aspect == contract.identity_aspect()
                && identity_field == contract.identity_field()
                && status_aspect == contract.status_aspect()
                && status_field == contract.status_field()
                && target_relation == contract.target_relation()
                && principal_entity == contract.principal_entity()
                && principal_identity_aspect == contract.principal_identity_aspect()
                && principal_identity_field == contract.principal_identity_field()
                && *principal_identity_scalar_family == contract.principal_identity_scalar_family()
                && principal_identity_value_type == contract.principal_identity_value_type()
        )
    });
    let recipe = contract.principal_identity_binding();
    let exact_value_binding = schema
        .value_bindings()
        .field(
            recipe.locus().entity(),
            recipe.locus().aspect(),
            recipe.locus().field(),
        )
        .is_some_and(|binding| {
            binding.identity() == recipe.binding_identity()
                && binding.binding_type() == recipe.binding_type()
                && binding.value_type() == recipe.value_type()
                && binding.is_identity()
        });
    if recipe.locus().owner_kind().is_entity() && exact && exact_value_binding {
        Ok(())
    } else {
        Err(denial(
            DenialKind::BindingPrincipalMeaningChanged,
            descriptor.identity(),
        ))
    }
}

fn install_limits(
    descriptor: &ApplicationQueryBindingDescriptor,
) -> Result<WorthQueryInstalledApplicationQueryLimits, WorthQueryApplicationQueryInstallationDenial>
{
    let declared = descriptor.limits();
    install_declared_limits(declared.maximum_results(), descriptor.identity())
}

fn install_declared_limits(
    declared_results: usize,
    subject: &str,
) -> Result<WorthQueryInstalledApplicationQueryLimits, WorthQueryApplicationQueryInstallationDenial>
{
    let maximum_results = NonZeroUsize::new(declared_results)
        .ok_or_else(|| denial(DenialKind::BindingResultLimitIsZero, subject))?;
    Ok(WorthQueryInstalledApplicationQueryLimits::new(
        maximum_results,
    ))
}

fn denial(kind: DenialKind, subject: &str) -> WorthQueryApplicationQueryInstallationDenial {
    WorthQueryApplicationQueryInstallationDenial::new(kind, subject)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn result_cardinality_installs_and_zero_is_refused() {
        assert_eq!(
            install_declared_limits(1, "binding")
                .unwrap()
                .maximum_results()
                .get(),
            1
        );
        assert_eq!(
            install_declared_limits(0, "binding").unwrap_err().kind(),
            DenialKind::BindingResultLimitIsZero
        );
    }
}
