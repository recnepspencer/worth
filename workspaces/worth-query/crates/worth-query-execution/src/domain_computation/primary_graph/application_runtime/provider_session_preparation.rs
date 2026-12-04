//! A real installed Home fences a portable grant before constructing live work.
use super::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::provider_session::graph_provider::bounded_step::provider_anchor::WorthQueryGraphProviderAnchor;
use crate::domain_computation::{
    WorthQueryPreparedProviderSession, WorthQueryProviderSessionFailure,
    WorthQueryProviderSessionGrant, WorthQueryProviderSessionReceiver,
};
use std::sync::Arc;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProviderSessionGrantInternalPort as _;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// The receiving runtime supplies its actual provider and Home witness.
    /// Only a current grant may construct the run, reads and product resources.
    pub fn prepare_provider_session_grant<'run>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'run>,
        grant: WorthQueryProviderSessionGrant,
        receiver: impl FnOnce() -> Result<
            WorthQueryProviderSessionReceiver<'run>,
            WorthQueryProviderSessionFailure,
        >,
    ) -> Result<WorthQueryPreparedProviderSession<'run>, WorthQueryProviderSessionFailure> {
        let (owner, provider) = session_receiver_facts(
            self.inner.primary_graph_authority(),
            &self.inner.product_runtime,
        );
        grant.prepare_with_receiver(phase, Some(owner), &provider, receiver)
    }
}

fn session_receiver_facts(
    authority: &worth_query_installation::facade::WorthQueryInstalledGraphParticipationAuthority,
    product: &crate::domain_computation::execution_runtime::product_world::WorthQueryProductRuntime,
) -> (
    worth_runtime_world::facade::RuntimeWorldOwnerIdentity,
    Arc<WorthQueryGraphProviderAnchor>,
) {
    let provider = authority
        .retain_provider_anchor::<WorthQueryGraphProviderAnchor>()
        .expect("a published primary graph retains its original provider");
    (product.owner_ref().owner_identity(), provider)
}
