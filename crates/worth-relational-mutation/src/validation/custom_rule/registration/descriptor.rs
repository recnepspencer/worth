//! Basic installed rule identity checks, before executable erasure.
use super::{CustomInvariantDescriptor, CustomInvariantRegistration};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CustomInvariantRegistrationError {
    EmptyRuleId,
    EmptyDisplayName,
    AggregateExecutionPoint,
}

impl std::fmt::Display for CustomInvariantRegistrationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::EmptyRuleId => "invariant rule identity is empty",
            Self::EmptyDisplayName => "invariant display name is empty",
            Self::AggregateExecutionPoint => {
                "a custom rule cannot execute at the aggregate proposed-state point"
            }
        })
    }
}

impl CustomInvariantRegistration {
    pub(super) fn validate_descriptor(
        descriptor: &CustomInvariantDescriptor,
    ) -> Result<(), CustomInvariantRegistrationError> {
        if descriptor.identity.rule_id.as_str().trim().is_empty() {
            return Err(CustomInvariantRegistrationError::EmptyRuleId);
        }
        if descriptor.display_name.trim().is_empty() {
            return Err(CustomInvariantRegistrationError::EmptyDisplayName);
        }
        if descriptor.operational.execution_point
            == worth_relational_contracts::internal_port::validation::data::execution::InvariantExecutionPoint::ProposedState
        {
            return Err(CustomInvariantRegistrationError::AggregateExecutionPoint);
        }
        Ok(())
    }
}
