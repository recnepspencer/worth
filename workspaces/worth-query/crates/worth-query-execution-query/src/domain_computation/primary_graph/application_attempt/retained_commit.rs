use crate::domain_computation::primary_graph::ReadObservationRuntimeExt;
use std::sync::Arc;
use worth_query_execution_lineage::facade::ports::CommittedProductPublicationInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductObservationLeaseInternalPort as _;

use super::{WorthQueryApplicationCommitOutcome, WorthQueryApplicationCommitReceipt};
use crate::domain_computation::primary_graph::WorthQueryApplicationReadObservation;

/// The fresh performed carrier exists only for a publication that reserved it.
/// An idempotent replay remains descriptive and cannot create a new lease.
pub enum WorthQueryApplicationRetainedCommitOutcome {
    Committed {
        receipt: WorthQueryApplicationCommitReceipt,
        retained: Arc<WorthQueryApplicationReadObservation>,
    },
    Other(WorthQueryApplicationCommitOutcome),
}

mod coordination;
