//! A merge's resolutions in canonical order, named by one digest.

use std::collections::BTreeMap;
use std::fmt;

use worth_id::{usize_to_u64, CommitId, Derivation, Domain};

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
    pub fn digest(&self) -> ApprovalDigest {
        let hash = Derivation::new(Domain::MergePlan)
            .fixed(&self.target.to_bytes())
            .fixed(&self.source.to_bytes())
            .u64(usize_to_u64(self.bases.len()));
        let hash = (self.bases.iter()).fold(hash, |hash, base| hash.fixed(&base.to_bytes()));
        self.seal(hash)
    }

    /// Canonical choices without ancestry. A branch proposal supplies its
    /// own head bindings, so a moving target need not change this value.
    pub fn resolutions_digest(&self) -> ApprovalDigest {
        self.seal(Derivation::new(Domain::MergePlan).framed(b"choices"))
    }

    fn seal(&self, hash: Derivation) -> ApprovalDigest {
        let hash = (self.resolutions.iter()).fold(
            hash.u64(usize_to_u64(self.resolutions.len())),
            |hash, (subject, resolution)| hash.framed(subject).framed(resolution),
        );
        ApprovalDigest(hash.finish())
    }
}

/// The SHA-256 name of a proposal, including its subject and intent.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ApprovalDigest([u8; 32]);

impl ApprovalDigest {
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
impl std::str::FromStr for ApprovalDigest {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Error> {
        worth_id::parse_digest(text)
            .map(Self)
            .ok_or(Error::MalformedPlanDigest)
    }
}

impl fmt::Display for ApprovalDigest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        worth_id::fmt_digest(&self.0, formatter)
    }
}

impl TryFrom<&[u8]> for ApprovalDigest {
    type Error = Error;
    fn try_from(bytes: &[u8]) -> Result<Self, Error> {
        bytes
            .try_into()
            .map(Self)
            .map_err(|_| Error::MalformedPlanDigest)
    }
}
