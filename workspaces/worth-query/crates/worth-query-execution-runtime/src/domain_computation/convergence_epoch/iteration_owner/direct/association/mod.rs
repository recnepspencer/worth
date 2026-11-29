//! Move-only association of every authority axis in a direct iteration.

use crate::domain_computation::{WorthQueryAdmittedDirectRun, WorthQueryRunningDirectRun};

mod admit;
mod completion;

pub use admit::admit_epoch;

use super::super::iteration_association::IterationAssociation;
use crate::domain_computation::managed_run::execution_lane::Direct;

pub(super) type DirectIterationAssociation<Managed> = IterationAssociation<Managed, Direct>;

use super::super::epoch::EpochAssociation;

type DirectAdmittedEpochAssociation = EpochAssociation<WorthQueryAdmittedDirectRun>;
pub(super) type DirectIteratingEpochAssociation = EpochAssociation<WorthQueryRunningDirectRun>;

mod test_host_policy;
