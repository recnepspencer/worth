//! One permission owner for fresh source intent and retained-source readmission.
use super::*;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductObservationLeaseInternalPort as _;

mod coordination;
