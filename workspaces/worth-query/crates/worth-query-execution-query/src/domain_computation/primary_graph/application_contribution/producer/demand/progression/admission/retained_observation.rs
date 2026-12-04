//! A demand at a retained observation older than the head.
//!
//! Commits after that observation do not apply to it. It settles on the
//! output current at its own snapshot, with no producer contact and no
//! registry row: the lineage row its observation selects is verified at
//! that snapshot, with everything the row consumed, before the demand is
//! admitted, and its first advance answers with that settlement. An
//! observation whose output is not current there stops `Superseded`:
//! nothing is produced into the past.

use crate::domain_computation::primary_graph::OutputDemandSettlementReusedExt;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::ObservedSourceInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;

use super::*;

mod coordination;
