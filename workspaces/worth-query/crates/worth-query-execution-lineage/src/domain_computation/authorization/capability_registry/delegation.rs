use crate::domain_computation::authorization::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use worth_foundational::facade::{AspectFieldLocator, AspectValue};
use worth_query_declaration::facade::application_capability::{
    ApplicationCapabilityDelegationRule, ApplicationCapabilityRelationDimension,
    ApplicationCapabilitySelfGrantRule, ErasedApplicationCapabilityContract,
};
use worth_relational::facade::authorization::{
    RelationalAuthorizationTraversal, RelationalAuthorizationTraversalDirection,
};

use super::{field_binding, WorthQueryCapabilityContextAnchor};
use crate::domain_computation::authorization::capability_binding_lowering::{
    field_locator, kind, relation,
};
use crate::domain_computation::authorization::lowering::lower_authorization_traversal;
use crate::domain_computation::authorization::WorthQueryOperationAuthorizationDenial;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphLayout;

pub struct WorthQueryCapabilityDelegationBindings {
    pub rule: ApplicationCapabilityDelegationRule,
    /// The delegation lineage of a workflow-tenure grant; `None` when standing.
    pub lineage: Option<WorthQueryCapabilityLineageBindings>,
    pub grantee: RelationalAuthorizationTraversal,
    pub grantee_from_grant: RelationalAuthorizationTraversal,
    pub resource: RelationalAuthorizationTraversal,
    /// Continuation traversals from `resource`'s target to the descendant scope
    /// when this capability uses a context-rooted `ApplicationCapabilityResourcePath`.
    pub resource_extent: Vec<RelationalAuthorizationTraversal>,
    /// Context anchor for the root parent entity of a rooted resource path.
    pub resource_root_anchor: Option<WorthQueryCapabilityContextAnchor>,
    pub related: Option<RelationalAuthorizationTraversal>,
    pub action: AspectFieldLocator,
    pub purpose: AspectFieldLocator,
    pub disclosure: Option<AspectFieldLocator>,
    pub magnitude: Option<AspectFieldLocator>,
    pub active_status: (AspectFieldLocator, AspectValue),
    /// Present for every delegable (workflow-tenure) grant, whose window
    /// installation requires closed; a standing grant may leave either open.
    pub not_before: Option<AspectFieldLocator>,
    pub not_after: Option<AspectFieldLocator>,
    pub activation: Option<WorthQueryCapabilityDelegationActivationBindings>,
    pub revocation: Option<WorthQueryCapabilityRevocationBindings>,
    pub self_grant: ApplicationCapabilitySelfGrantRule,
}

/// The workflow binding and delegation lineage only a workflow-tenure grant has.
pub struct WorthQueryCapabilityLineageBindings {
    pub parent: RelationalAuthorizationTraversal,
    pub grantor: RelationalAuthorizationTraversal,
    pub grant_workflow: AspectFieldLocator,
    pub resource_workflow: AspectFieldLocator,
    pub remaining: AspectFieldLocator,
}

impl WorthQueryCapabilityDelegationBindings {
    /// The lineage a delegation transition walks, refusing a standing grant.
    pub fn delegable_lineage(
        &self,
        capability: &str,
    ) -> Result<&WorthQueryCapabilityLineageBindings, WorthQueryOperationAuthorizationDenial> {
        self.lineage.as_ref().ok_or_else(|| {
            WorthQueryOperationAuthorizationDenial::new(
                crate::domain_computation::authorization::WorthQueryOperationAuthorizationDenialKind::Refused(
                    AuthorizationRefusal::DelegationRejected,
                ),
                capability,
            )
        })
    }

    /// The closed validity window a delegated child is proposed in. Every
    /// delegable grant has one; an open window refuses delegation.
    pub fn delegable_validity(
        &self,
        capability: &str,
    ) -> Result<(&AspectFieldLocator, &AspectFieldLocator), WorthQueryOperationAuthorizationDenial>
    {
        self.not_before
            .as_ref()
            .zip(self.not_after.as_ref())
            .ok_or_else(|| {
                WorthQueryOperationAuthorizationDenial::new(
                    crate::domain_computation::authorization::WorthQueryOperationAuthorizationDenialKind::Refused(
                        AuthorizationRefusal::DelegationRejected,
                    ),
                    capability,
                )
            })
    }
}

pub struct WorthQueryCapabilityDelegationActivationBindings {
    pub operation: String,
    pub operation_type: String,
    pub input_type: String,
    pub identity: AspectFieldLocator,
    pub context_relations: Vec<RelationalAuthorizationTraversal>,
}

pub struct WorthQueryCapabilityRevocationBindings {
    pub operation: String,
    pub operation_type: String,
    pub input_type: String,
    pub identity: AspectFieldLocator,
    pub revoked_status: (AspectFieldLocator, AspectValue),
}

impl WorthQueryCapabilityDelegationBindings {
    pub fn compile(
        contract: &ErasedApplicationCapabilityContract,
        layout: &WorthQueryPrimaryGraphLayout,
    ) -> Result<Self, WorthQueryOperationAuthorizationDenial> {
        let delegation = contract.delegation();
        let currentness = contract.constraints().currentness();
        let validity = currentness.validity();
        let active_status = (
            field_locator(layout, currentness.active_status().field())?,
            currentness.active_status().value().clone(),
        );
        Ok(Self {
            rule: contract.composition().propagation().delegation(),
            lineage: lineage_bindings(contract, layout)?,
            grantee: relation(
                layout,
                delegation.grantee(),
                RelationalAuthorizationTraversalDirection::Forward,
            )?,
            grantee_from_grant: relation(
                layout,
                delegation.grantee(),
                RelationalAuthorizationTraversalDirection::Reverse,
            )?,
            resource: relation(
                layout,
                contract.target().resource(),
                RelationalAuthorizationTraversalDirection::Forward,
            )?,
            resource_extent: contract
                .target()
                .resource_path()
                .traversals()
                .iter()
                .map(|step| lower_authorization_traversal(layout, step))
                .collect::<Result<Vec<_>, _>>()?,
            resource_root_anchor: contract
                .target()
                .resource_path()
                .root_slot()
                .map(|slot| {
                    Ok(WorthQueryCapabilityContextAnchor {
                        ordinal: 2,
                        kind: kind(layout, slot.entity())?,
                        context: slot.context().into(),
                        context_type: slot.context_identity().as_str().into(),
                        slot: slot.slot().into(),
                        slot_type: slot.slot_identity().as_str().into(),
                        entity: slot.entity().into(),
                    })
                })
                .transpose()?,
            related: match contract.target().relation() {
                ApplicationCapabilityRelationDimension::NotApplicable => None,
                ApplicationCapabilityRelationDimension::Bound(binding) => Some(relation(
                    layout,
                    binding,
                    RelationalAuthorizationTraversalDirection::Forward,
                )?),
            },
            action: field_locator(layout, contract.target().action().field())?,
            purpose: field_locator(layout, contract.target().purpose().field())?,
            disclosure: field_binding(contract.target().field())
                .map(|binding| field_locator(layout, binding))
                .transpose()?,
            magnitude: field_binding(contract.constraints().magnitude())
                .map(|binding| field_locator(layout, binding))
                .transpose()?,
            active_status: active_status.clone(),
            not_before: validity
                .not_before()
                .map(|bound| field_locator(layout, bound))
                .transpose()?,
            not_after: validity
                .not_after()
                .map(|bound| field_locator(layout, bound))
                .transpose()?,
            self_grant: delegation.self_grant(),
            activation: delegation
                .activation()
                .map(|activation| {
                    Ok(WorthQueryCapabilityDelegationActivationBindings {
                        operation: activation.operation().operation().to_string(),
                        operation_type: activation.operation().operation_type().to_string(),
                        input_type: activation.operation().input_type().to_string(),
                        identity: field_locator(layout, activation.identity())?,
                        context_relations: activation
                            .context_relations()
                            .iter()
                            .map(|binding| {
                                relation(
                                    layout,
                                    binding,
                                    RelationalAuthorizationTraversalDirection::Forward,
                                )
                            })
                            .collect::<Result<Vec<_>, _>>()?,
                    })
                })
                .transpose()?,
            revocation: delegation
                .revocation()
                .map(|revocation| {
                    let revoked_status = (
                        field_locator(layout, revocation.revoked_status().field())?,
                        revocation.revoked_status().value().clone(),
                    );
                    if revoked_status.0 != active_status.0 || revoked_status.1 == active_status.1 {
                        return Err(WorthQueryOperationAuthorizationDenial::new(
                            crate::domain_computation::authorization::WorthQueryOperationAuthorizationDenialKind::Refused(AuthorizationRefusal::InconsistentDecision),
                            contract.name(),
                        ));
                    }
                    Ok(WorthQueryCapabilityRevocationBindings {
                        operation: revocation.operation().operation().to_string(),
                        operation_type: revocation.operation().operation_type().to_string(),
                        input_type: revocation.operation().input_type().to_string(),
                        identity: field_locator(layout, revocation.identity())?,
                        revoked_status,
                    })
                })
                .transpose()?,
        })
    }
}

/// Workflow binding and lineage appear together (installation refuses a
/// mixture); a standing grant lowers neither.
fn lineage_bindings(
    contract: &ErasedApplicationCapabilityContract,
    layout: &WorthQueryPrimaryGraphLayout,
) -> Result<Option<WorthQueryCapabilityLineageBindings>, WorthQueryOperationAuthorizationDenial> {
    let workflow = contract.constraints().currentness().workflow();
    match (workflow, contract.delegation().lineage()) {
        (None, None) => Ok(None),
        (Some(workflow), Some(lineage)) => Ok(Some(WorthQueryCapabilityLineageBindings {
            parent: relation(
                layout,
                lineage.parent(),
                RelationalAuthorizationTraversalDirection::Forward,
            )?,
            grantor: relation(
                layout,
                lineage.grantor(),
                RelationalAuthorizationTraversalDirection::Reverse,
            )?,
            grant_workflow: field_locator(layout, workflow.grant())?,
            resource_workflow: field_locator(layout, workflow.resource())?,
            remaining: field_locator(layout, lineage.limit())?,
        })),
        _ => Err(super::super::authorization_denial(
            contract.name(),
            "capability tenure mixes workflow and standing bindings",
        )),
    }
}
