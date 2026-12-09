//! The decisions the lifecycle tables drive: which states each fence
//! admits (the two-dimensional fence table), which protection flags each
//! check reads, and the protection refusal a gate pass clears itself of.

use worth_authz::{BranchOperation, BranchProtection};
use worth_id::BranchId;

use super::commit_table::CommitLifecycle;
use super::home_table::HomeOperation;
use super::stage::{Fence, ProtectionCheck};
use super::state::HomeLifecycle;
use crate::Error;

impl Fence {
    /// Whether a home in `state` admits an operation behind this fence:
    ///
    /// | fence                  | Open | Closing | Sealed | Closed |
    /// |------------------------|------|---------|--------|--------|
    /// | SessionThenPublication | yes  | no      | no     | no     |
    /// | Publication            | yes  | no      | no     | no     |
    /// | EntryThenPublication   | yes  | no      | no     | no     |
    /// | HolderEntry            | yes  | no      | no     | no     |
    /// | Drain                  | yes  | yes     | no     | no     |
    /// | WriterOnly             | yes  | yes     | yes    | yes    |
    /// | CloseItself            | yes  | yes     | yes    | yes    |
    pub const fn admits(self, state: HomeLifecycle) -> bool {
        match (self, state) {
            (
                Self::SessionThenPublication
                | Self::Publication
                | Self::EntryThenPublication
                | Self::HolderEntry
                | Self::Drain
                | Self::WriterOnly
                | Self::CloseItself,
                HomeLifecycle::Open,
            )
            | (Self::Drain | Self::WriterOnly | Self::CloseItself, HomeLifecycle::Closing)
            | (
                Self::WriterOnly | Self::CloseItself,
                HomeLifecycle::Sealed | HomeLifecycle::Closed,
            ) => true,
            (
                Self::SessionThenPublication
                | Self::Publication
                | Self::EntryThenPublication
                | Self::HolderEntry,
                HomeLifecycle::Closing | HomeLifecycle::Sealed | HomeLifecycle::Closed,
            )
            | (Self::Drain, HomeLifecycle::Sealed | HomeLifecycle::Closed) => false,
        }
    }
}

impl ProtectionCheck {
    /// The protection operations this check asks the branch's protection
    /// about, each refused by its own flag.
    pub const fn operations(self) -> &'static [BranchOperation] {
        match self {
            Self::None => &[],
            Self::DirectWriteWithActor => &[BranchOperation::DirectWrite],
            Self::MergeIntoAndSource => {
                &[BranchOperation::MergeInto, BranchOperation::MergeAsSource]
            }
            Self::Delete => &[BranchOperation::Delete],
            Self::BranchFrom => &[BranchOperation::BranchFrom],
        }
    }

    /// Refuses when `protection` of `branch` forbids what this check owns
    /// outright. A direct write is decided by the commit's write
    /// authorization and a merge by the merge gate, each with the actor's
    /// rights, so neither is decided here.
    pub(crate) fn clear(self, branch: BranchId, protection: BranchProtection) -> Result<(), Error> {
        let refused = match self {
            Self::None | Self::DirectWriteWithActor | Self::MergeIntoAndSource => None,
            Self::Delete => protection
                .forbids_delete()
                .then_some(worth_authz::Error::DeleteForbidden { branch }),
            Self::BranchFrom => protection
                .forbids_branch_from()
                .then_some(worth_authz::Error::BranchFromForbidden { branch }),
        };
        refused.map_or(Ok(()), |refused| Err(refused.into()))
    }
}

/// The table row of an operation a gate pass is minted for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Gated {
    Commit(CommitLifecycle),
    Home(HomeOperation),
}

impl Gated {
    pub(crate) const fn fence(self) -> Fence {
        match self {
            Self::Commit(op) => op.spec().fence,
            Self::Home(op) => op.spec().fence,
        }
    }

    pub(crate) const fn protection(self) -> ProtectionCheck {
        match self {
            Self::Commit(op) => op.spec().protection,
            Self::Home(op) => op.spec().protection,
        }
    }
}
