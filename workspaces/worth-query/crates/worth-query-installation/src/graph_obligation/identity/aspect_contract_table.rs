//! Identity-local contract interning, in canonical scope first-use order.
use std::collections::BTreeMap;

use worth_foundational::facade::CanonicalDigestDerivationDenial;
use worth_foundational_identities::facade::CanonicalDigestId;

use crate::application_schema::CanonicalAspectContractCommitment;
use crate::canonical_digest_derivation::InstallationCanonicalIdentityBasis;

#[derive(Default)]
pub(super) struct AspectContractTable {
    slots: BTreeMap<CanonicalDigestId, usize>,
}

impl AspectContractTable {
    pub(super) fn encode_reference(
        &mut self,
        basis: &mut InstallationCanonicalIdentityBasis,
        locus: &str,
        contract: &CanonicalAspectContractCommitment,
    ) -> Result<(), CanonicalDigestDerivationDenial> {
        let digest = contract.digest();
        let next = self.slots.len();
        let slot = match self.slots.entry(digest) {
            std::collections::btree_map::Entry::Occupied(slot) => *slot.get(),
            std::collections::btree_map::Entry::Vacant(slot) => {
                let prefix = format!("aspect-contract[{next}]");
                basis.text(format!("{prefix}.version"), contract.version())?;
                basis.digest(format!("{prefix}.digest"), digest)?;
                slot.insert(next);
                next
            }
        };
        basis.unsigned_usize(locus, slot)
    }
}

#[cfg(test)]
mod tests;
