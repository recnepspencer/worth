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
}

/// Every ref edit one publication applies, in the order it was asked for.
/// Empty for a movement that edits no other ref.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PublicationEdits(Arc<[PublicationEdit]>);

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
        Self(edits.into())
    }
}
