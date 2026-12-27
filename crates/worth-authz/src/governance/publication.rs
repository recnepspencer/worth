//! The ref edits one publication applies in the frame that moves its
//! branch's head: what the publisher asked for, never what a hidden row or
//! ref holds.

use std::sync::Arc;

use worth_id::{BranchId, CommitId};

use super::BranchProtection;

/// Where a pin or a tag points. A branch head is read at transaction
/// entry, even after an undo. A landed commit is the result of the same
/// frame's preceding advance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RefOrigin {
    BranchHead,
    LandedCommit,
}

/// One ref edit.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PublicationEdit {
    /// Opens an immutable branch `name` under `protection`.
    Pin {
        name: String,
        origin: RefOrigin,
        protection: BranchProtection,
    },
    /// Points the target's `slot`, which holds `expected`, at `origin`.
    Tag {
        slot: u32,
        expected: Option<CommitId>,
        origin: RefOrigin,
    },
    /// Shares `branch` under `protection`, as a freeze does; `None` makes
    /// it private.
    Share {
        branch: BranchId,
        protection: Option<BranchProtection>,
    },
    /// Closes `source` atomically in the same publication that merges it into
    /// `merged_into`, checking `Delete` authority inside the merge fence.
    CloseMergedSource {
        source: BranchId,
        merged_into: BranchId,
    },
}

/// Every ref edit one publication applies, in the order it was asked for.
/// Empty for a movement that edits no other ref.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PublicationEdits(Arc<[PublicationEdit]>, Option<Box<SignedAction>>);

impl PublicationEdits {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &PublicationEdit> {
        self.0.iter()
    }
}

impl From<&[PublicationEdit]> for PublicationEdits {
    fn from(edits: &[PublicationEdit]) -> Self {
        Self(edits.into(), None)
    }
}

/// The declared action admitted with a merge. Stored in the account and
/// receipt, and lent to gates only after the nonce has been staged.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SignedAction {
    pub name: String,
    pub version: u16,
    pub subject: worth_id::EntityId,
    pub digest: [u8; 32],
}

impl PublicationEdits {
    pub fn signed(&self) -> Option<&SignedAction> {
        self.1.as_deref()
    }
    pub fn admitted(mut self, action: Option<SignedAction>) -> Self {
        self.1 = action.map(Box::new);
        self
    }
}

use worth_value::{ColumnReader, ColumnWriter, TypeFingerprint, WorthBinaryValue};

impl WorthBinaryValue for SignedAction {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.signed_action", 1)
        .__derived_field("name", String::FINGERPRINT)
        .__derived_field("version", u16::FINGERPRINT)
        .__derived_field("subject", worth_id::EntityId::FINGERPRINT)
        .__derived_field("digest", <[u8; 32]>::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 1;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), worth_value::Error> {
        out.write(&self.name)?;
        out.write(&self.version)?;
        out.write(&self.subject)?;
        out.write(&self.digest)
    }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        Ok(Self {
            name: input.read()?,
            version: input.read()?,
            subject: input.read()?,
            digest: input.read()?,
        })
    }
}

use super::{QuorumExpr, RuleId};
use crate::IntentDigest;
use std::num::NonZeroU8;
use worth_id::{Derivation, EntityId};
/// Additional mandatory clauses. There is no bypass or replacement mode.
#[derive(Clone, Debug, Default)]
// v2-guard: plain-data
pub struct ExtraClauses {
    groups: Vec<(RuleId, EntityId, NonZeroU8, bool)>,
    pub require_fresh_auth: bool,
}

impl ExtraClauses {
    #[must_use]
    pub fn group(
        mut self,
        id: RuleId,
        group: EntityId,
        count: NonZeroU8,
        distinct_from_authors: bool,
    ) -> Self {
        self.groups.push((id, group, count, distinct_from_authors));
        self
    }
    pub fn rules(&self) -> impl Iterator<Item = (RuleId, QuorumExpr)> + '_ {
        self.groups
            .iter()
            .map(|&(id, group, count, distinct_from_authors)| {
                (
                    id,
                    QuorumExpr::Group {
                        group,
                        count,
                        distinct_from_authors,
                    },
                )
            })
    }
}

/// Exact heads by default. An optional application intent is in addition
/// to the native edit list and resolutions, never a substitute for them.
#[derive(Clone, Debug, Default)]
// v2-guard: plain-data
pub struct BranchIntent {
    pub source_pinned: bool,
    pub extra: ExtraClauses,
    pub payload: Option<IntentDigest>,
}

impl BranchIntent {
    /// Extend the native proposal with the caller's freshness, payload and group clauses.
    pub fn bind(&self, mut hash: Derivation) -> Derivation {
        let extra = &self.extra;
        hash = hash
            .u64(u64::from(extra.require_fresh_auth))
            .framed(self.payload.as_ref().map_or(&[][..], |p| p.as_bytes()));
        for (id, group, count, separate) in &extra.groups {
            hash = hash
                .u64(u64::from(id.get()))
                .fixed(&group.to_le_bytes())
                .u64(u64::from(count.get()))
                .u64(u64::from(*separate));
        }
        hash
    }
}
