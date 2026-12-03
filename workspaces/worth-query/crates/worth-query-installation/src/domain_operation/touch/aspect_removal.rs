//! Installation-owned meaning for removal of one exact Optional entity aspect.
use crate::application_schema::CanonicalAspectContractCommitment;
use std::sync::Arc;
use worth_foundational::facade::AspectContract;
use worth_query_declaration::facade::application_schema::ApplicationSchemaBindingIdentity;
/// Only installation can issue a whole-parent removal scope.
/// ```compile_fail
/// use worth_query_installation::facade::WorthQueryOperationAspectRemovalScope;
/// let constructor = WorthQueryOperationAspectRemovalScope::new;
/// ```
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryOperationAspectRemovalScope {
    schema: ApplicationSchemaBindingIdentity,
    entity: String,
    contract: AspectContract,
    canonical_contract_commitment: CanonicalAspectContractCommitment,
    material: Arc<str>,
}
impl WorthQueryOperationAspectRemovalScope {
    pub(crate) fn new(
        schema: ApplicationSchemaBindingIdentity,
        entity: String,
        installed: &crate::application_schema::WorthQueryInstalledApplicationAspectContract,
    ) -> Self {
        Self {
            schema,
            entity,
            contract: installed.contract().clone(),
            canonical_contract_commitment: installed.canonical_contract_commitment().clone(),
            material: installed.retain_canonical_contract_material(),
        }
    }
    pub fn schema(&self) -> &ApplicationSchemaBindingIdentity {
        &self.schema
    }
    pub fn entity(&self) -> &str {
        &self.entity
    }
    pub fn contract(&self) -> &AspectContract {
        &self.contract
    }
    pub(crate) const fn canonical_contract_commitment(&self) -> &CanonicalAspectContractCommitment {
        &self.canonical_contract_commitment
    }
    pub(crate) fn canonical_contract_material(&self) -> &str {
        &self.material
    }
}
