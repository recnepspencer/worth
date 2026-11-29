//! Move-only association of every authority axis in a workflow iteration.

use crate::domain_computation::{WorthQueryAdmittedWorkflowRun, WorthQueryRunningWorkflowRun};

mod admit;
mod completion;

pub use admit::admit_epoch;

use super::super::iteration_association::IterationAssociation;
use crate::domain_computation::managed_run::execution_lane::Workflow;

pub(super) type WorkflowIterationAssociation<Managed> = IterationAssociation<Managed, Workflow>;

use super::super::epoch::EpochAssociation;

type WorkflowAdmittedEpochAssociation = EpochAssociation<WorthQueryAdmittedWorkflowRun>;
pub(super) type WorkflowIteratingEpochAssociation = EpochAssociation<WorthQueryRunningWorkflowRun>;

mod test_host_policy;
