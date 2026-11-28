//! One correspondence retention predicate with optional before-work admission.

use std::convert::Infallible;

use super::{BridgeAuthorizationDecisionEvidence, BridgeAuthorizationRuntime};

#[derive(Debug, Eq, PartialEq)]
pub enum BridgeAuthorizationRetentionStop<Stop> {
    Admission(Stop),
    AccountingOverflow,
}

enum RetentionStep {
    Lookup(usize),
    Selected,
}

impl BridgeAuthorizationRuntime {
    pub fn retains(&self, evidence: &BridgeAuthorizationDecisionEvidence) -> bool {
        self.retains_with(evidence, &mut |_| Ok::<_, Infallible>(()))
            .unwrap_or_else(|impossible| match impossible {})
    }

    pub fn retains_admitted<Stop>(
        &self,
        evidence: &BridgeAuthorizationDecisionEvidence,
        mut admit: impl FnMut(u64, u64) -> Result<(), Stop>,
    ) -> Result<bool, BridgeAuthorizationRetentionStop<Stop>> {
        use BridgeAuthorizationRetentionStop as Denial;
        // Pay the map/evidence header reads before measuring the selected
        // ordered descent. No allocation occurs in this retention predicate.
        admit(3, 0).map_err(Denial::Admission)?;
        self.retains_with(evidence, &mut |step| match step {
            RetentionStep::Lookup(entries) => {
                let levels = if entries == 0 {
                    0
                } else {
                    entries.ilog2() as usize + 1
                };
                let comparisons = entries
                    .min(11)
                    .checked_mul(levels)
                    .and_then(|count| count.checked_mul(32))
                    .and_then(|work| work.checked_add(1))
                    .ok_or(Denial::AccountingOverflow)?;
                admit(
                    u64::try_from(comparisons).map_err(|_| Denial::AccountingOverflow)?,
                    0,
                )
                .map_err(Denial::Admission)
            }
            // Signal compares graph identity, the policy digest, and authority.
            RetentionStep::Selected => admit(1 + 32 + 1, 0).map_err(Denial::Admission),
        })
    }

    fn retains_with<Stop>(
        &self,
        evidence: &BridgeAuthorizationDecisionEvidence,
        prepare: &mut impl FnMut(RetentionStep) -> Result<(), Stop>,
    ) -> Result<bool, Stop> {
        prepare(RetentionStep::Lookup(self.correspondences.len()))?;
        let Some(installed) = self.correspondences.get(&evidence.correspondence()) else {
            return Ok(false);
        };
        prepare(RetentionStep::Selected)?;
        Ok(installed.signal_policy.retains(evidence.signal()))
    }
}
