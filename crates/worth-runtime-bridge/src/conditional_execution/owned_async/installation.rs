use std::sync::PoisonError;

use crate::facade::{
    BridgeAsyncSourceDeclarationDraft, BridgeAsyncSourceDeclarationRejection,
    LoweredBridgeAsyncSourceDeclaration,
};

use super::super::BridgeOwnedSignalRuntime;
use super::BridgeOwnedAsyncRequestResponseDeclaration;

pub(in crate::conditional_execution) struct BridgeInstalledOwnedAsyncDeclaration {
    pub(super) lowered: LoweredBridgeAsyncSourceDeclaration,
    pub(in crate::conditional_execution) source:
        super::definition_source::OwnedAsyncDefinitionSource,
}

impl BridgeOwnedSignalRuntime {
    pub(in crate::conditional_execution) fn install_owned_async_request_response(
        &mut self,
        declaration: BridgeOwnedAsyncRequestResponseDeclaration,
    ) -> Result<LoweredBridgeAsyncSourceDeclaration, BridgeAsyncSourceDeclarationRejection> {
        if declaration.process_local_retention && declaration.managed_queue_capacity.is_none() {
            return Err(BridgeAsyncSourceDeclarationRejection::new(
                crate::facade::BridgeAsyncSourceDeclarationRejectionKind::SignalDeclarationRejected,
                "process-local resource retention requires an installed managed queue",
            ));
        }
        if self
            .async_declarations
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .contains_key(&declaration.identity)
        {
            return Err(BridgeAsyncSourceDeclarationRejection::new(
                crate::facade::BridgeAsyncSourceDeclarationRejectionKind::SignalDeclarationRejected,
                "owned async declaration identity is already installed",
            ));
        }
        let description = declaration.description();
        let (node, lowered) = if let Some(key) = &declaration.keyed {
            self.install_keyed_owned_async(&declaration, key)?
        } else {
            let node = self.signal_runtime_mut().graph_mut().node().build();
            let result = self.install_unkeyed_owned_async(&declaration, node);
            match result {
                Ok(lowered) => (node, lowered),
                Err(denial) => {
                    let _ = self.signal_runtime_mut().graph_mut().unregister_node(node);
                    return Err(denial);
                }
            }
        };
        self.async_declarations
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(
                declaration.identity,
                BridgeInstalledOwnedAsyncDeclaration {
                    lowered: lowered.clone(),
                    source: super::definition_source::OwnedAsyncDefinitionSource {
                        node,
                        description,
                    },
                },
            );
        Ok(lowered)
    }

    fn install_unkeyed_owned_async(
        &mut self,
        declaration: &BridgeOwnedAsyncRequestResponseDeclaration,
        node: worth_signal::facade::NodeId,
    ) -> Result<LoweredBridgeAsyncSourceDeclaration, BridgeAsyncSourceDeclarationRejection> {
        let resource = declaration.signal_declaration(node)?;
        let validated = self
            .bridge
            .validate_async_source_declaration(source_draft(declaration, &resource))?;
        self.signal_runtime_mut()
            .declare_resource_node(resource.clone())
            .map_err(signal_denial)?;
        self.finish_owned_async_installation(&validated, resource)
    }

    fn install_keyed_owned_async(
        &mut self,
        declaration: &BridgeOwnedAsyncRequestResponseDeclaration,
        key: &super::BridgeOwnedAsyncComputationKey,
    ) -> Result<
        (
            worth_signal::facade::NodeId,
            LoweredBridgeAsyncSourceDeclaration,
        ),
        BridgeAsyncSourceDeclarationRejection,
    > {
        use worth_signal::facade::{AsyncNodeCapabilityDeclaration, Recipe, SignalError};

        let runtime = self.signal_runtime_mut();
        let key = key.signal_key();
        let family = runtime
            .define(Recipe::new(key.family, (), ()))
            .map_err(signal_denial)?;
        let binding = family
            .keyed(key.key)
            .declare_configured_async_capability(runtime, |node| {
                declaration
                    .signal_declaration(node)
                    .map(AsyncNodeCapabilityDeclaration::from_legacy_resource_declaration)
                    .map_err(|error| SignalError::invalid_input(error.detail()))
            })
            .map_err(signal_denial)?;
        let node = binding.node();
        let resource = declaration.signal_declaration(node)?;
        let validated = self
            .bridge
            .validate_async_source_declaration(source_draft(declaration, &resource))?;
        let lowered = self.finish_owned_async_installation(&validated, resource)?;
        Ok((node, lowered))
    }

    fn finish_owned_async_installation(
        &mut self,
        validated: &crate::facade::ValidatedBridgeAsyncSourceDeclaration,
        resource: worth_signal::facade::ResourceNodeDeclaration,
    ) -> Result<LoweredBridgeAsyncSourceDeclaration, BridgeAsyncSourceDeclarationRejection> {
        let descriptor = self
            .signal_runtime_mut()
            .resource_descriptor_for_node(resource.node())
            .cloned()
            .ok_or_else(|| {
                signal_denial("owned Signal runtime lost its installed resource descriptor")
            })?;
        Ok(
            LoweredBridgeAsyncSourceDeclaration::from_request_response_parts(
                validated, resource, descriptor,
            ),
        )
    }

    pub fn owned_async_declaration_count(&self) -> usize {
        self.execution_view().owned_async_declaration_count()
    }
}

pub(super) fn source_draft(
    declaration: &BridgeOwnedAsyncRequestResponseDeclaration,
    resource: &worth_signal::facade::ResourceNodeDeclaration,
) -> BridgeAsyncSourceDeclarationDraft {
    BridgeAsyncSourceDeclarationDraft::request_response(
        crate::facade::BridgeAsyncSourceDeclarationIdentity::admit_bridge_owned(
            declaration.identity.clone(),
        ),
        crate::facade::BridgeAsyncSourceLegacyDeclarationIdentity::admit_bridge_owned(format!(
            "owned-async-internal:{}",
            declaration.identity
        )),
        resource.clone(),
    )
}

fn signal_denial(error: impl std::fmt::Display) -> BridgeAsyncSourceDeclarationRejection {
    BridgeAsyncSourceDeclarationRejection::new(
        crate::facade::BridgeAsyncSourceDeclarationRejectionKind::SignalDeclarationRejected,
        error.to_string(),
    )
}
