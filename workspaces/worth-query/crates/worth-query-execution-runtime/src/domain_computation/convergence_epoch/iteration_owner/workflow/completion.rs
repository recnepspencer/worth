use super::super::outcomes::WorthQueryConvergenceIterationOutcome;
use super::WorthQueryIteratingWorkflowConvergenceEpoch;
use crate::domain_computation::managed_run::execution_lane::Workflow;

pub type WorthQueryWorkflowConvergenceIterationOutcome =
    WorthQueryConvergenceIterationOutcome<WorthQueryIteratingWorkflowConvergenceEpoch, Workflow>;
