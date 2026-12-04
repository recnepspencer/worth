//! Original output basis DATA is resolved only by World's actual history owner.
use crate::domain_computation::primary_graph::WorthQueryOutputDemandDenial as Denial;
use crate::domain_computation::primary_graph::WorthQueryOutputDemandDenialKind as Kind;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;

fn unavailable() -> Denial {
    Denial::new(
        Kind::RetainedBasisUnavailable,
        "recorded output basis has no World original",
    )
}

mod coordination;
