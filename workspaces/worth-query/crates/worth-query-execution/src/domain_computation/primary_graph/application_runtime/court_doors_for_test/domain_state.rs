//! Sealed test doors over this module's private members.
use super::*;
use crate::domain_computation::authorization::WorthQueryInstalledAuthorizationRegistry;
use crate::domain_computation::execution_runtime::WorthQueryExecutionRuntime;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    #[doc(hidden)]
    pub fn primary_provider_for_test(&self) -> &std::sync::Arc<WorthQueryPrimaryGraphProvider> {
        &self.inner.primary_provider
    }
}

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    #[doc(hidden)]
    pub fn product_runtime_for_test(
        &self,
    ) -> &crate::domain_computation::execution_runtime::product_world::WorthQueryProductRuntime
    {
        &self.inner.product_runtime
    }
}

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    #[doc(hidden)]
    pub fn authority_identity_for_test(
        &self,
    ) -> crate::domain_computation::execution_runtime::WorthQueryRuntimeAuthorityIdentity {
        self.inner.execution().authority_identity()
    }
}

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    #[doc(hidden)]
    pub fn primary_graph_for_test(&self) -> Option<&super::super::super::WorthQueryPrimaryGraph> {
        self.inner.primary_graph()
    }
}

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    #[doc(hidden)]
    pub fn authorization_for_test(&self) -> &Arc<WorthQueryInstalledAuthorizationRegistry> {
        &self.inner.authorization
    }
}

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    #[doc(hidden)]
    pub fn installed_packages_for_test(
        &self,
    ) -> &worth_query_installation::facade::WorthQueryInstalledPackageIndex {
        self.inner.installed_packages()
    }
}

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    #[doc(hidden)]
    pub fn installed_operations_for_test(
        &self,
    ) -> &Arc<worth_query_installation::facade::InstalledOperationCatalog> {
        &self.inner.installed_operations
    }
}

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    #[doc(hidden)]
    pub fn output_demands_for_test(
        &self,
    ) -> &super::super::super::application_output_demand::WorthQueryOutputDemandRegistry {
        &self.inner.outputs.output_demands
    }
}

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    #[doc(hidden)]
    pub fn relational_branch_identity_for_test(
        &self,
    ) -> &worth_relational::facade::branch::RelationalBranchIdentity {
        &self.inner.relational_branch_identity
    }
}

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    #[doc(hidden)]
    pub fn execution_for_test(&self) -> &WorthQueryExecutionRuntime {
        self.inner.execution()
    }
}

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    #[doc(hidden)]
    pub fn execution_mut_for_test(&mut self) -> &mut WorthQueryExecutionRuntime {
        self.inner.execution_mut()
    }
}

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    #[doc(hidden)]
    pub fn primary_graph_authority_for_test(
        &self,
    ) -> &worth_query_installation::facade::WorthQueryInstalledGraphParticipationAuthority {
        self.inner.primary_graph_authority()
    }
}

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    #[doc(hidden)]
    pub fn output_producer_routes_mut_for_test(
        &mut self,
    ) -> &mut super::super::super::application_contribution::WorthQueryInstalledOutputProducerRoutes
    {
        &mut self.inner.outputs.output_producer_routes
    }
}

use crate::facade::causal_inspection::WorthQueryBridgeCausalReportingDenial;
use worth_runtime_bridge::facade::{
    BridgeCausalExplanationEnvelope, BridgeConditionalCausalEnvelopeRequest, RuntimeBridge,
};

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    #[doc(hidden)]
    pub fn ordinary_for_test(&self) -> &RuntimeBridge {
        self.inner.bridge.ordinary()
    }
}
impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Lower-owner reporting only; no fresh Query read or disclosure is admitted.
    #[doc(hidden)]
    pub fn assemble_native_causal_report_for_test(
        &self,
        request: BridgeConditionalCausalEnvelopeRequest,
    ) -> Result<BridgeCausalExplanationEnvelope, WorthQueryBridgeCausalReportingDenial> {
        let owner = self.inner.bridge.conditional();
        owner
            .memory()
            .map_err(WorthQueryBridgeCausalReportingDenial::Owner)?
            .assemble_conditional_causal_envelope(request)
            .map_err(WorthQueryBridgeCausalReportingDenial::Envelope)
    }
}
