//! Compile construction-local node ordinals into the original programme's slots.
use super::SignalRuntime;
use crate::data::handle::NodeId;
use crate::durability::{
    SignalAuthoredImage, SignalAuthoredImageDenial, SignalDurableTierVocabulary,
    SignalRuntimeAuthoredImage,
};
use std::collections::BTreeMap;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::DurableSignalBranchIdentity;

impl<D, I, E, Ctx, T> SignalRuntime<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord,
    T: Copy + Ord,
{
    /// Emit descriptive successor images. Only branch-owner readmission
    /// may adopt these declarations and preserve the original authority.
    pub fn capture_programme_images(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        branch: DurableSignalBranchIdentity,
        vocabulary: &SignalDurableTierVocabulary<T>,
        order: &BTreeMap<NodeId, NodeId>,
    ) -> Result<(SignalAuthoredImage, SignalRuntimeAuthoredImage), SignalAuthoredImageDenial> {
        let graph = self.graph();
        let config = self.config();
        let (graph_image, config_image) = if order.is_empty() {
            (
                graph.capture_authored_image(execution, branch)?,
                config.capture_authored_image(graph, vocabulary, branch, execution)?,
            )
        } else {
            let order = graph.complete_programme_slot_order(order)?;
            (
                graph.capture_reordered_authored_image(execution, branch, &order)?,
                config.capture_reordered_authored_image(
                    graph, vocabulary, branch, &order, execution,
                )?,
            )
        };
        Ok((graph_image, config_image))
    }
}
