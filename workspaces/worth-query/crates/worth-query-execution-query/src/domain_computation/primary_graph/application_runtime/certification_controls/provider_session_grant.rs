//! The runtime arms only its installed provider's grant preparation boundary.
use super::super::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::provider_session::graph_provider::bounded_step::provider_anchor::WorthQueryGraphProviderAnchor;
use crate::domain_computation::{
    WorthQueryProviderSessionGrantControlDenial, WorthQueryProviderSessionGrantControlForTest,
};
use worth_query_execution_runtime::facade::ports::GraphProviderAnchorInternalPort as _;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Capture the next authentic grant before any physical provider callback.
    #[doc(hidden)]
    pub fn capture_next_provider_session_grant_for_test(
        &self,
    ) -> Result<
        WorthQueryProviderSessionGrantControlForTest,
        WorthQueryProviderSessionGrantControlDenial,
    > {
        capture_next_grant(self.primary_graph_authority())
    }
}

fn capture_next_grant(
    authority: &worth_query_installation::facade::WorthQueryInstalledGraphParticipationAuthority,
) -> Result<WorthQueryProviderSessionGrantControlForTest, WorthQueryProviderSessionGrantControlDenial>
{
    authority
        .retain_provider_anchor::<WorthQueryGraphProviderAnchor>()
        .expect("published primary authority retains its original provider")
        .session_grant_control()
        .arm()
}
