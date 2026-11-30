//! The Home's durable identity domain, minted once at creation.

use super::ApplicationHomeDescriptorDenial as Denial;
use worth_foundational::facade::HomeIncarnationDomain;

pub(super) fn mint() -> Result<HomeIncarnationDomain, Denial> {
    let mut entropy = [0; 32];
    getrandom::fill(&mut entropy).map_err(|_| Denial::EntropyUnavailable)?;
    HomeIncarnationDomain::from_entropy(entropy).ok_or(Denial::EntropyUnavailable)
}
