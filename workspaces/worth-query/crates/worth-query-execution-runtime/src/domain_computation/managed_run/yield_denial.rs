use std::sync::Arc;

use super::graph_execution_lane::GraphExecutionLane;
use super::paused_graph_execution::PausedGraphExecution;
use super::{WorthQueryManagedRunCounters, WorthQueryYieldTransitionCounters};

pub struct YieldDenied<Lane: GraphExecutionLane, Kind> {
    pub(super) kind: Kind,
    pub(super) detail: Arc<str>,
    pub(super) paused: PausedGraphExecution<Lane>,
    pub(super) counters: WorthQueryYieldTransitionCounters,
}

impl<Lane: GraphExecutionLane, Kind: Copy> YieldDenied<Lane, Kind> {
    pub const fn kind(&self) -> Kind {
        self.kind
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }

    pub const fn counters(&self) -> WorthQueryYieldTransitionCounters {
        self.counters
    }

    pub fn run_counters(&self) -> &WorthQueryManagedRunCounters {
        &self.paused.active.running.counters
    }

    pub fn into_paused(self) -> PausedGraphExecution<Lane> {
        self.paused
    }
}
