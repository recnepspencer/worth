//! Readmitted source data joins actual World history before issuing local custody.

use crate::domain_computation::primary_graph::WorthQueryOutputDemandDenial as Denial;
use crate::domain_computation::primary_graph::WorthQueryOutputDemandDenialKind as Kind;

fn unavailable() -> Denial {
    Denial::new(
        Kind::RetainedBasisUnavailable,
        "required source has no exact admitted World history",
    )
}

mod coordination;
