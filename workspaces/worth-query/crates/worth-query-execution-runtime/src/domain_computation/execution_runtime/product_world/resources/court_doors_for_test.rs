//! Sealed test doors over this module's private members.
use super::*;

impl WorthQueryProductWorldResources {
    #[doc(hidden)]
    pub fn budgets_for_test(&self) -> &RuntimeWorldBudgets {
        Self::budgets(self)
    }
}

impl WorthQueryProductWorldResources {
    #[doc(hidden)]
    pub fn into_parts_for_test(
        self,
    ) -> (
        RuntimeWorldBudgets,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock,
        super::super::super::WorthQueryInvalidationResources,
        WorthQueryProductExecution,
    ) {
        super::into_world_installation_resources(self)
    }
}

impl WorthQueryProductExecution {
    #[doc(hidden)]
    pub fn authority_for_test(&self) -> &Option<Arc<ExecutionAuthority>> {
        &self.authority
    }
}

impl WorthQueryProductExecution {
    #[doc(hidden)]
    pub fn policy_for_test(&self) -> &ExecutionRequestPolicy {
        &self.policy
    }
}

impl WorthQueryProductExecution {
    #[doc(hidden)]
    pub fn authority_into_for_test(self) -> Option<Arc<ExecutionAuthority>> {
        self.authority
    }
}
