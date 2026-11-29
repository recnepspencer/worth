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

impl<Lane: GraphExecutionLane + 'static, Kind: std::fmt::Debug + Send + Sync + 'static>
    std::fmt::Display for YieldDenied<Lane, Kind>
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Yield denied.")
    }
}

impl<Lane: GraphExecutionLane + 'static, Kind: std::fmt::Debug + Send + Sync + 'static>
    std::fmt::Debug for YieldDenied<Lane, Kind>
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("YieldDenied")
            .finish_non_exhaustive()
    }
}

impl<Lane: GraphExecutionLane + 'static, Kind: std::fmt::Debug + Send + Sync + 'static>
    std::error::Error for YieldDenied<Lane, Kind>
{
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
