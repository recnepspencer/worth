//! Explicit action routes remain separate from automatic control and historical Back.
use super::{CompiledWorkflowConnectionKind, CompiledWorkflowDefinition};
use worth_relational::facade::identity::EntityId;
impl CompiledWorkflowDefinition {
    pub fn has_back_action(&self, source: EntityId) -> bool {
        self.outgoing(source).any(|edge| {
            matches!(
                self.publication.connections[edge.connection].kind.as_ref(),
                CompiledWorkflowConnectionKind::BackAction { .. }
            )
        })
    }
    pub fn back_action(
        &self,
        source: EntityId,
    ) -> Result<
        (
            &super::CompiledWorkflowNode,
            &CompiledWorkflowConnectionKind,
        ),
        worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial,
    > {
        let mut actions = self.outgoing(source).filter_map(|edge| {
            let kind = self.publication.connections[edge.connection].kind.as_ref();
            matches!(kind, CompiledWorkflowConnectionKind::BackAction { .. })
                .then_some((&self.publication.nodes[edge.peer], kind))
        });
        let action = actions.next();
        match (action, actions.next()) {
            (Some(action), None) => Ok(action),
            _ => Err(worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial::new(
                worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind::WorkflowTransitionNodeUnsupported,
                "workflow head has no single declared business Back action")),
        }
    }
}
