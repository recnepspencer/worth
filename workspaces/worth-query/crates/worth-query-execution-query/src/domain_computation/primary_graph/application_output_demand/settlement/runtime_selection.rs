//! Runtime settlement selection and current source-fact lookup.

use super::runtime::OutputDemandSettlementRuntimeExt;
use super::*;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::OutputDemandSettlementInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;

mod coordination;
