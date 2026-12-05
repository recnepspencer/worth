//! Immutable predecessor selection for applied owned-key reads.
use super::{admitted_definition::navigation, basis_selection::PreparedIndexBasisSelection};
use super::{Arc, IndexDefinitionCatalog, IndexDefinitionReadBinding};
use crate::branch::indexes::data::DerivedIndexGeneration;
use crate::contracts::{
    execution::denial_cause::RelationalExecutionDenialCause as Cause,
    indexes::data::owned_key::OwnedKeyScope,
};
use worth_execution::MapKernelContext;
use worth_relational_branch::internal_port::branch::basis::{
    AdmittedRelationalBranchBasis, AdmittedRelationalBranchBasisFieldsPort as _,
};

#[derive(Clone, Debug)]
pub struct PinnedOwnedKeyPredecessor {
    catalog: Arc<IndexDefinitionCatalog>,
    empty_root: bool,
    branch: Option<Arc<PreparedIndexBasisSelection>>,
    global: Option<Arc<PreparedIndexBasisSelection>>,
}

impl IndexDefinitionReadBinding {
    /// Capture exact selections in constant retained space, independent of the
    /// number of definitions and the number of rows they retain.
    pub fn pin_owned_key_predecessor(
        &self,
        context: &mut MapKernelContext<'_, '_>,
        basis: &AdmittedRelationalBranchBasis,
    ) -> Result<PinnedOwnedKeyPredecessor, Cause> {
        let state = self.state.read();
        let root = &basis.owner_inner().root;
        let select = |scope, context: &mut MapKernelContext<'_, '_>| {
            let Some(receipt) = root.commit_receipt() else {
                return Ok::<_, Cause>(None);
            };
            navigation(context, state.bases.len(), 1).map_err(Cause::from)?;
            Ok(state
                .bases
                .get(scope, receipt.version_id)
                .filter(|selection| {
                    selection.commit == receipt.commit_id
                        && selection.schema == root.schema_authority().schema_version()
                })
                .cloned())
        };
        Ok(PinnedOwnedKeyPredecessor {
            catalog: Arc::clone(&state.catalog),
            empty_root: root.commit_receipt().is_none(),
            branch: select(Some(basis.identity().branch_id()), context)?,
            global: select(None, context)?,
        })
    }
}

impl PinnedOwnedKeyPredecessor {
    /// An empty predecessor is affirmative evidence, distinct from a missing
    /// exact generation.
    pub fn generation(
        &self,
        context: &mut MapKernelContext<'_, '_>,
        requested: OwnedKeyScope<'_>,
    ) -> Result<Option<Arc<DerivedIndexGeneration>>, Cause> {
        let unavailable = Cause::EquivalenceContractUnavailable;
        navigation(context, self.catalog.definition_count(), 1).map_err(Cause::from)?;
        let definition = self
            .catalog
            .definitions
            .get(&requested.index_id)
            .ok_or(unavailable)?;
        let scope = OwnedKeyScope::of(definition).ok_or(unavailable)?;
        if scope.relation_kind_id != requested.relation_kind_id
            || scope.child_kind_id != requested.child_kind_id
            || scope.key_locator != requested.key_locator
        {
            return Err(unavailable);
        }
        if self.empty_root {
            return Ok(None);
        }
        let selection = if definition.branch_scoped {
            &self.branch
        } else {
            &self.global
        };
        let selection = selection.as_ref().ok_or(unavailable)?;
        navigation(context, self.catalog.definition_count(), 1).map_err(Cause::from)?;
        if let Some(generation) = selection.generation(requested.index_id) {
            return Ok(Some(generation));
        }
        navigation(context, self.catalog.definition_count(), 1).map_err(Cause::from)?;
        if selection.generation_is_empty(requested.index_id) {
            return Ok(None);
        }
        Err(unavailable)
    }
}
