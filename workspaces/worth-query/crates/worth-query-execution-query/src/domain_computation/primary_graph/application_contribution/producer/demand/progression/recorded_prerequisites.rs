//! Cold prerequisite closure joins existing installed executors only on demand.
use super::*;

fn unavailable() -> WorthQueryOutputDemandDenial {
    WorthQueryOutputDemandDenial::new(
        WorthQueryOutputDemandDenialKind::RequiredSuccessorStateUnavailable,
        "recorded prerequisite closure",
    )
}

mod coordination;
