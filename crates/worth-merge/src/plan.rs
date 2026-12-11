//! A merge's resolutions in canonical order, named by one digest.

use std::collections::BTreeMap;
use std::fmt;

use sha2::{Digest, Sha256};
use worth_id::{usize_to_u64, CommitId};

use crate::Error;

/// Every subject a merge resolves, with the bytes of its resolution.
///
/// Bases form a set and subjects are kept in byte order, so the digest
/// depends only on what the plan decides, never on the order it was built in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergePlan {
    target: CommitId,
    source: CommitId,
    bases: Vec<CommitId>,
    resolutions: BTreeMap<Vec<u8>, Vec<u8>>,
}

impl MergePlan {
    /// Starts an empty plan for merging `source` into `target` over `bases`.
    pub fn new(target: CommitId, source: CommitId, bases: &[CommitId]) -> Self {
        let mut bases = bases.to_vec();
        bases.sort_unstable();
        bases.dedup();
        Self {
            target,
            source,
            bases,
            resolutions: BTreeMap::new(),
        }
    }

    /// Records how `subject` resolves. A subject resolves once.
    pub fn resolve(&mut self, subject: &[u8], resolution: &[u8]) -> Result<(), Error> {
        if self.resolutions.contains_key(subject) {
            return Err(Error::DuplicatePlanSubject);
        }
        self.resolutions
            .insert(subject.to_vec(), resolution.to_vec());
        Ok(())
    }

    pub fn target(&self) -> CommitId {
        self.target
    }

    pub fn source(&self) -> CommitId {
        self.source
    }

    /// The distinct merge bases, ascending.
    pub fn bases(&self) -> &[CommitId] {
        &self.bases
    }

    /// How many subjects the plan resolves.
    pub fn len(&self) -> usize {
        self.resolutions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.resolutions.is_empty()
    }

    /// The canonical digest of the plan.
    pub fn digest(&self) -> MergePlanDigest {
        let mut hash = Sha256::new();
        hash.update(b"worth.merge.plan.v1\0");
        hash.update(self.target.to_bytes());
        hash.update(self.source.to_bytes());
        hash.update(usize_to_u64(self.bases.len()).to_le_bytes());
        for base in &self.bases {
            hash.update(base.to_bytes());
        }
        hash.update(usize_to_u64(self.resolutions.len()).to_le_bytes());
        for (subject, resolution) in &self.resolutions {
            hash.update(usize_to_u64(subject.len()).to_le_bytes());
            hash.update(subject);
            hash.update(usize_to_u64(resolution.len()).to_le_bytes());
            hash.update(resolution);
        }
        MergePlanDigest(hash.finalize().into())
    }
}

/// The SHA-256 name of a [`MergePlan`].
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct MergePlanDigest([u8; 32]);

impl MergePlanDigest {
    /// The digest whose bytes are `bytes`, as [`Self::to_bytes`] gave them.
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub const fn to_bytes(self) -> [u8; 32] {
        self.0
    }

    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// Parses the 64 lowercase or uppercase hexadecimal digits [`Display`]
/// writes, so a digest round-trips through text.
impl std::str::FromStr for MergePlanDigest {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Error> {
        let (pairs, []) = text.as_bytes().as_chunks::<2>() else {
            return Err(Error::MalformedPlanDigest);
        };
        let mut bytes = [0u8; 32];
        if pairs.len() != bytes.len() {
            return Err(Error::MalformedPlanDigest);
        }
        for (byte, [high, low]) in bytes.iter_mut().zip(pairs) {
            *byte = (nibble(*high)? << 4) | nibble(*low)?;
        }
        Ok(Self(bytes))
    }
}

fn nibble(digit: u8) -> Result<u8, Error> {
    match digit {
        b'0'..=b'9' => Ok(digit - b'0'),
        b'a'..=b'f' => Ok(digit - b'a' + 10),
        b'A'..=b'F' => Ok(digit - b'A' + 10),
        _ => Err(Error::MalformedPlanDigest),
    }
}

impl fmt::Display for MergePlanDigest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0
            .iter()
            .try_for_each(|byte| write!(formatter, "{byte:02x}"))
    }
}
