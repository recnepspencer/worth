mod builder;
mod comparison;
mod condition;
mod condition_parameter;
mod declaration;
mod dependency;
mod location;
mod markers;
mod node_posture;
mod output_contract;
mod reference;
mod temporal;
mod trigger;
mod validation;

pub use builder::WorthQueryPortableConditionalNodeBuilder;
pub use comparison::{
    WorthQueryArtifactReuseEquivalence, WorthQueryComparatorRequirement,
    WorthQueryOutputEquivalenceRequirement,
};
pub use condition::{
    WorthQueryConditionalConditionClass, WorthQueryConditionalEvaluationCondition,
    WorthQueryDeltaComparisonDomain, WorthQueryDeltaThreshold,
    WorthQueryPortableConditionalConditionParts, WorthQueryPortableDeltaThresholdDenial,
    WorthQueryPortableDeltaThresholdParts, WorthQueryThresholdBoundary,
};
pub use condition_parameter::{
    WorthQueryPortableConditionParameter, WorthQueryPortableConditionParameterValue,
};
pub use declaration::{
    WorthQueryPortableConditionalNodeDeclaration, WorthQueryPortableConditionalNodeParts,
};
pub use dependency::{
    WorthQueryConditionalGraphReadRole, WorthQuerySemanticDependencyCanonicalBasis,
    WorthQuerySemanticLocality, WorthQuerySemanticTruthDependency,
    WorthQuerySemanticTruthDependencyDenial, WorthQueryTruthPartitionRole,
};
pub use location::WorthQueryConditionalNodeLocation;
pub use markers::{
    WorthQueryComparatorFamily, WorthQueryDomainConditionFamily, WorthQueryOnDemandTriggerFamily,
    WorthQueryPortableFamilyIdentityDenial, WorthQueryQuantityUnit, WorthQueryQuantityValueFamily,
    WorthQueryTypedFamilyIdentity,
};
pub use node_posture::{
    WorthQueryArtifactPosture, WorthQueryConditionalNodeContext, WorthQueryConditionalNodeRole,
    WorthQueryMaintenancePosture, WorthQueryOutputRelationship,
};
pub use output_contract::{
    WorthQueryConditionalConsequenceRole, WorthQueryConditionalNodeOutput,
    WorthQueryConditionalTouchRole,
};
pub use reference::{WorthQueryConditionalNodeMarker, WorthQueryConditionalNodeRef};
pub use temporal::{
    IntervalAnchor, MissedTickPolicy, TemporalConditionSpec, WorthQueryTemporalCondition,
    WorthQueryTemporalWake,
};
pub use trigger::WorthQueryConditionalTrigger;

pub use crate::conditional_output::{
    WorthQueryOperationEffectFamily, WorthQueryOperationProjectionRole,
    WorthQueryWorkflowValueContract,
};
pub(crate) use dependency::{contract_token, dependency_token, locality_token};

fn push_token(material: &mut String, label: &str, value: &str) {
    material.push_str(label);
    material.push('#');
    material.push_str(&value.len().to_string());
    material.push(':');
    material.push_str(value);
    material.push(';');
}

pub(crate) mod installation {
    pub use super::declaration::{artifact_name, maintenance_name, output_relationship_name};
    pub use super::node_posture::context_name;
    pub use super::temporal::interval_policy_tokens;
    pub use super::validation::{canonicalize_conditional_nodes, validate_conditional_nodes};
}

#[cfg(test)]
mod tests;
