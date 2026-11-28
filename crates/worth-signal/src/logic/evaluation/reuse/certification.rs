use crate::data::reuse::{
    NodeReuseContract, ReuseBoundaryEvidence, ReuseCertificationFailure, ReuseCertificationRecord,
};

use super::basis_resolution::ResolvedReuseDecision;
use super::boundary_checks::prove_reuse_boundaries;

pub(crate) fn certify_reuse_decision(
    contract: &NodeReuseContract,
    decision: &ResolvedReuseDecision,
    evidence: &ReuseBoundaryEvidence,
) -> Result<Option<ReuseCertificationRecord>, ReuseCertificationFailure> {
    if decision.basis.is_fresh_compute() {
        return Ok(None);
    }

    let proofs = prove_reuse_boundaries(contract, decision, evidence).map_err(|failure| {
        ReuseCertificationFailure {
            strategy: decision.strategy,
            source: decision.source,
            crossing: decision.crossing,
            failure,
        }
    })?;

    if !contract.retain_certification {
        return Ok(None);
    }

    Ok(Some(ReuseCertificationRecord {
        strategy: decision
            .strategy
            .expect("non-fresh reuse decisions must carry a strategy"),
        origin: decision.origin,
        source: decision.source,
        crossing: decision.crossing,
        proofs,
    }))
}

#[cfg(test)]
mod tests;
