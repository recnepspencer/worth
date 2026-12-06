use std::collections::BTreeMap;
use std::sync::Arc;

use worth_foundational::facade::AspectFieldLocator;
use worth_query_installation::facade::{
    ApplicationSchemaMember, ErasedApplicationSchemaDeclaration,
};
use worth_relational::facade::identity::KindId;
use worth_relational::facade::indexes::DerivedIndexId;

use super::{
    contract_space_exhausted, planned_field_locator, required_kind, WorthQueryPrimaryGraphLayout,
    WorthQuerySchemaLayoutDenial,
};

impl WorthQueryPrimaryGraphLayout {
    pub fn principal_binding(
        &self,
        name: &str,
    ) -> Option<&WorthQueryPrimaryPrincipalBindingLayout> {
        self.principal_bindings.get(name)
    }

    pub fn principal_bindings(
        &self,
    ) -> impl Iterator<Item = (&str, &WorthQueryPrimaryPrincipalBindingLayout)> {
        self.principal_bindings
            .iter()
            .map(|(name, layout)| (name.as_str(), layout))
    }

    pub fn principal_bindings_mut(
        &mut self,
    ) -> impl Iterator<Item = (&str, &mut WorthQueryPrimaryPrincipalBindingLayout)> {
        self.principal_bindings
            .iter_mut()
            .map(|(name, layout)| (name.as_str(), layout))
    }
}

/// The three field locators are fixed at lowering and shared, with the reads
/// derived from them, by every clone of the binding.
#[derive(Clone, Debug)]
pub struct WorthQueryPrimaryPrincipalBindingLayout {
    pub mapping_kind: KindId,
    pub relation_kind: KindId,
    pub principal_kind: KindId,
    pub index_id: DerivedIndexId,
    reads: Arc<WorthQueryPrincipalBindingReadPlan>,
}

impl WorthQueryPrimaryPrincipalBindingLayout {
    pub const fn selector_index(&self) -> DerivedIndexId {
        self.index_id
    }

    pub fn identity_locator(&self) -> &AspectFieldLocator {
        self.reads.identity_locator()
    }

    pub fn status_locator(&self) -> &AspectFieldLocator {
        self.reads.status_locator()
    }

    pub fn principal_identity_locator(&self) -> &AspectFieldLocator {
        self.reads.principal_identity_locator()
    }

    /// Projection scopes and authoritative locators of this binding's
    /// freshness reads.
    pub fn reads(&self) -> &WorthQueryPrincipalBindingReadPlan {
        &self.reads
    }
}

pub(super) fn lower_principal_bindings(
    schema: &ErasedApplicationSchemaDeclaration,
    entity_kinds: &BTreeMap<String, KindId>,
    relation_kinds: &BTreeMap<String, KindId>,
) -> Result<BTreeMap<String, WorthQueryPrimaryPrincipalBindingLayout>, WorthQuerySchemaLayoutDenial>
{
    let mut bindings = BTreeMap::new();
    for member in schema.members() {
        let ApplicationSchemaMember::PrincipalBinding {
            binding,
            global_source: None,
            mapping_entity,
            identity_aspect,
            identity_field,
            status_aspect,
            status_field,
            target_relation,
            principal_entity,
            principal_identity_aspect,
            principal_identity_field,
            ..
        } = member
        else {
            continue;
        };
        let index_ordinal =
            u64::try_from(bindings.len() + 1).map_err(|_| contract_space_exhausted())?;
        let reads = WorthQueryPrincipalBindingReadPlan::lower(
            planned_field_locator(identity_aspect, identity_field)?,
            planned_field_locator(status_aspect, status_field)?,
            planned_field_locator(principal_identity_aspect, principal_identity_field)?,
        );
        bindings.insert(
            binding.clone(),
            WorthQueryPrimaryPrincipalBindingLayout {
                mapping_kind: required_kind(entity_kinds, mapping_entity)?,
                relation_kind: required_kind(relation_kinds, target_relation)?,
                principal_kind: required_kind(entity_kinds, principal_entity)?,
                index_id: DerivedIndexId(index_ordinal),
                reads: Arc::new(reads),
            },
        );
    }
    Ok(bindings)
}

mod court_doors_for_test;
pub mod read_plan;
pub use read_plan::WorthQueryPrincipalBindingReadPlan;
