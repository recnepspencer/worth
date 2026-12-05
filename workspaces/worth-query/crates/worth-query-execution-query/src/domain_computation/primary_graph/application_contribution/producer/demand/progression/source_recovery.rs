use crate::domain_computation::primary_graph::ReadObservationRuntimeExt;

use worth_query_execution_runtime::facade::ports::ProductBranchInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductObservationLeaseInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
mod cold_source;
mod world_observation;

use crate::domain_computation::primary_graph::WorthQueryApplicationOutputDemandSource;

use crate::domain_computation::primary_graph::WorthQueryOutputDemandDenial;
use crate::domain_computation::primary_graph::WorthQueryOutputDemandDenialKind;

fn paired_source<Query, Value>(
    source: &WorthQueryApplicationOutputDemandSource<Query, Value>,
) -> Option<&crate::domain_computation::primary_graph::WorthQueryObservedSource<Query>> {
    source
        .observed_sources()
        .first()
        .filter(|_| source.rows().len() == 1 && source.observed_sources().len() == 1)
}

mod coordination;
