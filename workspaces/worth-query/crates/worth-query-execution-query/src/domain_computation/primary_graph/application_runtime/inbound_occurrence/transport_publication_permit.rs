//! Installed transport completion admission to the shared World publication lane.

use std::sync::Arc;

use worth_query_installation::facade::ApplicationSchema;

use super::{
    WorthQueryInstalledTransportCompletionBinding, WorthQueryPrimaryGraphApplicationRuntime,
};
use crate::domain_computation::application_aftermath::{
    WorthQueryInboundCustody, WorthQueryTransportPublicationPermit,
    WorthQueryTransportPublicationPermitDenial,
};

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn reserve_installed_transport_publication(
        &self,
        binding: &WorthQueryInstalledTransportCompletionBinding,
    ) -> Result<WorthQueryTransportPublicationPermit, WorthQueryTransportPublicationPermitDenial>
    {
        if binding.runtime() != self.runtime.authority_identity() {
            return Err(WorthQueryTransportPublicationPermitDenial::ForeignBinding);
        }
        WorthQueryInboundCustody::reserve_transport_publication(
            Arc::clone(&self.runtime.inbound_custody),
            binding.operation(),
            binding.contract(),
        )
    }
}

mod court_doors_for_test {
    use super::*;

    impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
        #[doc(hidden)]
        pub fn reserve_installed_transport_publication_for_test(
            &self,
            binding: &WorthQueryInstalledTransportCompletionBinding,
        ) -> Result<WorthQueryTransportPublicationPermit, WorthQueryTransportPublicationPermitDenial>
        {
            Self::reserve_installed_transport_publication(self, binding)
        }
    }
}
