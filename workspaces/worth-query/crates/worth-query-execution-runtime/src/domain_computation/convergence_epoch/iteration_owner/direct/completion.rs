use super::super::outcomes::WorthQueryConvergenceIterationOutcome;
use super::WorthQueryIteratingDirectConvergenceEpoch;
use crate::domain_computation::managed_run::execution_lane::Direct;

pub type WorthQueryDirectConvergenceIterationOutcome =
    WorthQueryConvergenceIterationOutcome<WorthQueryIteratingDirectConvergenceEpoch, Direct>;
