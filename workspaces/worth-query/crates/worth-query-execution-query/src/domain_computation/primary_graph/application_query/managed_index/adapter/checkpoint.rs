//! Encode only the retained node backing belonging to the typed installed provider.
use super::*;

impl<S, I, P> TypedIndexProvider<S, I, P>
where
    S: ApplicationSchema + 'static,
    I: ApplicationManagedIndexBinding<S>,
    P: WorthQueryManagedIndexProvider<S, I>,
{
    pub(super) fn encode_checkpoint_root(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        nodes: &(dyn Any + Send + Sync),
        position: &worth_relational::facade::runtime::ManagedIndexCheckpointPosition,
    ) -> Result<Option<Vec<u8>>, String> {
        let backing = nodes
            .downcast_ref::<node_backing::ProviderNodeBacking<S, I, P>>()
            .ok_or_else(|| "foreign managed index backing".to_owned())?;
        super::invocation::controlled(execution, |control| {
            let root = backing
                .nodes
                .root()
                .map(|root_id| backing.nodes.get(root_id, control))
                .transpose()?;
            Ok(self.provider.checkpoint_root(root, position))
        })
        .map_err(|cause| format!("{cause:?}"))?
    }
}

pub(super) fn typed_node<Node: Any + Send + Sync>(
    checkpoint: Option<Box<dyn Any + Send + Sync>>,
) -> Result<Option<Node>, WorthQueryManagedIndexStop> {
    checkpoint
        .map(|erased| erased.downcast::<Node>().map(|node| *node))
        .transpose()
        .map_err(|_| WorthQueryManagedIndexStop::ForeignNode)
}
