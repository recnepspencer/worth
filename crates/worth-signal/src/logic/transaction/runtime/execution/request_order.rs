use crate::data::error::SignalError;
use crate::data::graph::SignalGraph;
use crate::data::handle::NodeId;
use crate::data::node::NodeState;
use std::collections::BTreeSet;

pub(super) fn requested_dependency_order(
    graph: &SignalGraph,
    target: NodeId,
) -> Result<Vec<NodeId>, SignalError> {
    let mut discovered = BTreeSet::new();
    let mut order = Vec::new();
    let mut stack = vec![(target, false)];
    while let Some((node, expanded)) = stack.pop() {
        if expanded {
            order.push(node);
            continue;
        }
        if !discovered.insert(node) {
            continue;
        }
        stack.push((node, true));
        for dependency in graph.dependencies_of(node)?.iter().rev() {
            stack.push((dependency.source(), false));
        }
    }
    Ok(order)
}

/// Whether a requested dependency closure still needs a planner pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RequestedClosureState {
    /// Every member is clean. An unsettled path needs a non-clean node on it
    /// and the closure holds every node above the target, so a planner pass
    /// over it would schedule no task. A member the planner refuses is never
    /// evaluated, so it is never clean and the planner still refuses it.
    Settled,
    /// Some member is not clean.
    Unsettled,
}

pub(super) fn classify_requested_closure(
    graph: &SignalGraph,
    order: &[NodeId],
) -> Result<RequestedClosureState, SignalError> {
    for &node in order {
        if !matches!(graph.get_state(node)?, NodeState::Clean) {
            return Ok(RequestedClosureState::Unsettled);
        }
    }
    Ok(RequestedClosureState::Settled)
}
