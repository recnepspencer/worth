//! One directory on the answer and one independently attached blob per part.
use crate::{kernel, Error, PartIdentity};
use worth_id::Domain;
use worth_query_decl::lowering::Derivation;
use worth_query_decl::WorthBinaryValue;

mod pack;
pub use pack::pack_v1;
pub(crate) use pack::{content, encode_pack, pack_prefix, Pack};

/// The canonical directory on an answer. Pack ordering and ticket ids
/// never enter its commitment.
#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "worth.jobs.family_manifest")]
pub struct FamilyManifest {
    entries: Vec<PartIdentity>,
    digest: [u8; 32],
}

impl FamilyManifest {
    pub(crate) fn seal(expected: &[u64], entries: Vec<PartIdentity>) -> Result<Self, Error> {
        let keys: Vec<_> = entries.iter().map(|p| p.key).collect();
        if !kernel::merge_coordinates(expected, &keys) || keys.is_empty() {
            return Err(Error::PartsMismatch);
        }
        let digest = Self::commitment(&entries)?;
        Ok(Self { entries, digest })
    }

    pub(crate) fn valid(&self) -> Result<bool, Error> {
        let count = u64::try_from(self.entries.len()).map_err(|_| Error::FamilyTooLarge)?;
        if !(1..=crate::FamilyLimits::MAX_PARTS).contains(&count) {
            return Ok(false);
        }
        let keys: Vec<_> = self.entries.iter().map(|p| p.key).collect();
        Ok(kernel::merge_coordinates(&keys, &keys)
            && Self::commitment(&self.entries)? == self.digest)
    }

    fn commitment(entries: &[PartIdentity]) -> Result<[u8; 32], Error> {
        let count = u64::try_from(entries.len()).map_err(|_| Error::FamilyTooLarge)?;
        let mut h = Derivation::new(Domain::Effect)
            .fixed(b"worth.jobs.family.v1\0")
            .u64(count);
        for part in entries {
            h = h.u64(part.key).fixed(&part.digest).u64(part.bytes);
        }
        Ok(h.finish())
    }

    pub fn digest(&self) -> [u8; 32] {
        self.digest
    }
    pub fn entries(&self) -> &[PartIdentity] {
        &self.entries
    }
}
