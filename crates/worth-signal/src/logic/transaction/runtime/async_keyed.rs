use crate::data::async_node::{
    AsyncCapableNode, AsyncKeyedNodeCapabilityBinding, AsyncNodeCapabilityDeclaration,
    AsyncNodePayloadContract, AsyncNodeRequestIntent, AsyncNodeRevalidationIntent,
};
use crate::data::error::SignalError;

use super::{DefinedKeyedComputation, SignalRuntime};

impl<'a, T, F> DefinedKeyedComputation<'a, T, F>
where
    T: Copy + Ord,
{
    pub fn async_capability_declaration<D, I, E, Ctx>(
        &self,
        runtime: &mut SignalRuntime<D, I, E, Ctx, T>,
        payload_contract: AsyncNodePayloadContract,
    ) -> AsyncNodeCapabilityDeclaration
    where
        D: Copy + Ord + std::fmt::Debug + 'static,
        I: Copy + Ord,
    {
        AsyncNodeCapabilityDeclaration::new(self.node(runtime), payload_contract)
    }

    pub fn declare_async_capability<D, I, E, Ctx>(
        &self,
        runtime: &mut SignalRuntime<D, I, E, Ctx, T>,
        payload_contract: AsyncNodePayloadContract,
    ) -> Result<AsyncKeyedNodeCapabilityBinding, SignalError>
    where
        D: Copy + Ord + std::fmt::Debug + 'static,
        I: Copy + Ord,
    {
        self.declare_configured_async_capability(runtime, |node| {
            Ok(AsyncNodeCapabilityDeclaration::new(node, payload_contract))
        })
    }

    /// Installs the capability with the authored policies on this exact key.
    /// A refused first declaration releases the newly created graph owner.
    pub fn declare_configured_async_capability<D, I, E, Ctx>(
        &self,
        runtime: &mut SignalRuntime<D, I, E, Ctx, T>,
        declare: impl FnOnce(
            crate::data::handle::NodeId,
        ) -> Result<AsyncNodeCapabilityDeclaration, SignalError>,
    ) -> Result<AsyncKeyedNodeCapabilityBinding, SignalError>
    where
        D: Copy + Ord + std::fmt::Debug + 'static,
        I: Copy + Ord,
    {
        let (node, created) = runtime.config.resolve_defined_node_with_created(
            &mut runtime.graph,
            self.family(),
            self.key().clone(),
        );
        let installed = declare(node).and_then(|declaration| {
            if declaration.node() != node {
                return Err(SignalError::invalid_input(
                    "async declaration targets a different key",
                ));
            }
            runtime.declare_async_node_capability(declaration)
        });
        if let Err(error) = installed {
            if created {
                runtime.config.remove_keyed_node(self.family(), self.key());
                runtime.unregister_node(node)?;
            }
            return Err(error);
        }
        let bundle = runtime
            .async_node_capability_bundle_for_node(node)
            .expect("declared async capability lowers a bundle for the keyed node");
        runtime.with_resource_telemetry(|telemetry| {
            telemetry.async_node_family_binding_count += 1;
        });
        Ok(AsyncKeyedNodeCapabilityBinding::new(
            self.family().clone(),
            self.key().clone(),
            node,
            bundle.registry_digest().clone(),
            bundle.bundle_digest().clone(),
            bundle.payload_contract_digest().clone(),
        ))
    }

    pub fn attach_async_capability<D, I, E, Ctx>(
        &self,
        runtime: &mut SignalRuntime<D, I, E, Ctx, T>,
        payload_contract: AsyncNodePayloadContract,
    ) -> Result<AsyncCapableNode, SignalError>
    where
        D: Copy + Ord + std::fmt::Debug + 'static,
        I: Copy + Ord,
    {
        let node = self.node(runtime);
        runtime.attach_async_capability(AsyncNodeCapabilityDeclaration::new(node, payload_contract))
    }

    pub fn async_capable_node<D, I, E, Ctx>(
        &self,
        runtime: &mut SignalRuntime<D, I, E, Ctx, T>,
    ) -> Option<AsyncCapableNode>
    where
        D: Copy + Ord + std::fmt::Debug + 'static,
        I: Copy + Ord,
    {
        let node = self.node(runtime);
        runtime.async_capable_node(node)
    }

    pub fn async_request_intent<D, I, E, Ctx>(
        &self,
        runtime: &mut SignalRuntime<D, I, E, Ctx, T>,
    ) -> AsyncNodeRequestIntent
    where
        D: Copy + Ord + std::fmt::Debug + 'static,
        I: Copy + Ord,
    {
        AsyncNodeRequestIntent::new(self.node(runtime))
    }

    pub fn async_revalidation_intent<D, I, E, Ctx>(
        &self,
        runtime: &mut SignalRuntime<D, I, E, Ctx, T>,
    ) -> AsyncNodeRevalidationIntent
    where
        D: Copy + Ord + std::fmt::Debug + 'static,
        I: Copy + Ord,
    {
        AsyncNodeRevalidationIntent::new(self.node(runtime))
    }
}
