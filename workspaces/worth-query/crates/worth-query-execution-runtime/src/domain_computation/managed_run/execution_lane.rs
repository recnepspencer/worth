//! Lane-selected managed authority. The runtime is the only lane implementor.

use super::{WorthQueryDirectRunTerminal, WorthQueryWorkflowRunTerminal};

mod sealed {
    pub trait Sealed {}
}

pub trait ExecutionLane: sealed::Sealed {
    type Terminal;
    type EvidenceStage;
}

pub enum Direct {}
pub enum Workflow {}

impl sealed::Sealed for Direct {}
impl sealed::Sealed for Workflow {}

impl ExecutionLane for Direct {
    type Terminal = WorthQueryDirectRunTerminal;
    type EvidenceStage = ();
}

impl ExecutionLane for Workflow {
    type Terminal = WorthQueryWorkflowRunTerminal;
    type EvidenceStage = std::sync::Arc<str>;
}
