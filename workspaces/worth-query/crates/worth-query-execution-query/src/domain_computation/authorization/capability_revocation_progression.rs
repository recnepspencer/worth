//! Command/target binding for one exact capability revocation.

use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;
pub use worth_query_execution_attempt::facade::domain_computation::authorization::capability_revocation_progression::*;

use worth_foundational::facade::{AspectFieldLocator, AspectValue, CanonicalDigestWorkBudget};
use worth_query_declaration::facade::application_capability::ErasedApplicationCapabilityEntitySelector;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use worth_query_installation::facade::derive_capability_revocation_proposal_identity;
use worth_query_installation::facade::ApplicationSchema;
use worth_query_installation::facade::WorthQueryCanonicalWorkEvidence;
use worth_query_installation::facade::WorthQueryCapabilityRevocationProposalBasis;
use worth_query_installation::facade::WorthQueryInstalledApplicationCapability;
use worth_query_installation::facade::WorthQueryInstalledApplicationOperation;
use worth_relational::facade::identity::{EntityId, KindId};

use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial;

fn validate_operation<Operation, Input>(
    revocation: &super::capability_registry::WorthQueryCapabilityRevocationBindings,
    operation: &WorthQueryInstalledApplicationOperation<impl ApplicationSchema, Operation, Input>,
) -> Result<(), WorthQueryOperationAuthorizationDenial> {
    if revocation.operation == operation.operation()
        && revocation.operation_type == operation.operation()
        && revocation.input_type == operation.input_type()
    {
        Ok(())
    } else {
        Err(rejected(operation.operation()))
    }
}

fn validate_selector<Schema, Capability, Operation, Input>(
    selector: &ErasedApplicationCapabilityEntitySelector,
    capability: &WorthQueryInstalledApplicationCapability<Schema, Capability, Operation, Input>,
    identity: &AspectFieldLocator,
) -> Result<(), WorthQueryOperationAuthorizationDenial> {
    let declared = capability
        .contract()
        .delegation()
        .revocation()
        .ok_or_else(|| rejected(capability.contract().name()))?
        .identity();
    let exact = selector.entity() == declared.entity()
        && selector.aspect() == declared.aspect()
        && selector.field() == declared.field()
        && selector.scalar_family() == declared.scalar_family()
        && selector.value_type() == declared.value_type()
        && identity.field_path().fields().len() == 1;
    exact
        .then_some(())
        .ok_or_else(|| rejected("capability revocation target"))
}

#[allow(clippy::too_many_arguments)]
fn proposal_identity(
    capability: [u8; 32],
    resource: EntityId,
    target_kind: KindId,
    resource_relation: KindId,
    selector: &ErasedApplicationCapabilityEntitySelector,
    status: &AspectFieldLocator,
    active: &AspectValue,
    revoked: &AspectValue,
    budget: CanonicalDigestWorkBudget,
) -> Result<([u8; 32], WorthQueryCanonicalWorkEvidence), WorthQueryOperationAuthorizationDenial> {
    derive_capability_revocation_proposal_identity(
        WorthQueryCapabilityRevocationProposalBasis {
            capability,
            resource: (
                resource.partition_id.0,
                resource.local_slot.0,
                resource.generation.0,
            ),
            target_kind: target_kind.as_u32(),
            resource_relation: resource_relation.as_u32(),
            target_entity: selector.entity(),
            target_aspect: selector.aspect(),
            target_field: selector.field(),
            target_value_type: selector.value_type(),
            target_value: selector.value(),
            status_aspect: status.aspect().aspect_key().as_str(),
            status_field: status.field_path().fields()[0].as_str(),
            active,
            revoked,
        },
        budget,
    )
    .map_err(
        |worth_query_installation::facade::WorthQueryCapabilityRevocationProposalDenial| {
            rejected("revocation proposal")
        },
    )
}

fn rejected(subject: impl Into<String>) -> WorthQueryOperationAuthorizationDenial {
    WorthQueryOperationAuthorizationDenial::new(
        WorthQueryOperationAuthorizationDenialKind::Refused(
            AuthorizationRefusal::DelegationRejected,
        ),
        subject,
    )
}

mod coordination;
