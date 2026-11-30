//! Refusals and what the caller may do next.

use crate::{MergeSessionId, ProductRevision};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameDenial {
    Empty,
}

impl fmt::Display for NameDenial {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => formatter.write_str("a name cannot be empty"),
        }
    }
}

impl std::error::Error for NameDenial {}

/// Why a Semantic Git operation did not complete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeDenial {
    /// The target moved. Observe, propose and review again.
    Moved { current_revision: ProductRevision },
    /// Conflicts must be resolved in this session first.
    RequiresResolution(MergeSessionId),
    /// The caller lacks the required ability.
    Unauthorized,
    /// The caller may not see content the operation would disclose.
    DisclosureInsufficient,
    /// The branch's protection refuses this write.
    Protected,
    /// The migration refused and left its fork unchanged.
    MigrationRefused,
    /// The lease expired or the fork was already discarded.
    ForkExpired,
    /// The operation stopped before settlement. The same key may be retried.
    Unavailable,
    /// The reply was lost. Recover the fate from the destination.
    ReplyLost,
}

impl MergeDenial {
    /// The same arguments and key may be sent again.
    pub fn is_transient_retryable(&self) -> bool {
        matches!(self, Self::Unavailable)
    }

    /// The destination certainly recorded no settlement.
    pub fn is_definite_pre_settlement_refusal(&self) -> bool {
        match self {
            Self::Moved { .. }
            | Self::RequiresResolution(_)
            | Self::Unauthorized
            | Self::DisclosureInsufficient
            | Self::Protected
            | Self::MigrationRefused
            | Self::ForkExpired
            | Self::Unavailable => true,
            Self::ReplyLost => false,
        }
    }
}

impl fmt::Display for MergeDenial {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Moved { .. } => "the target moved",
            Self::RequiresResolution(_) => "conflicts require resolution",
            Self::Unauthorized => "the caller lacks the required ability",
            Self::DisclosureInsufficient => "the caller may not see the affected content",
            Self::Protected => "branch protection refuses this write",
            Self::MigrationRefused => "the migration was refused",
            Self::ForkExpired => "the fork has expired",
            Self::Unavailable => "the operation stopped before settlement",
            Self::ReplyLost => "the operation's outcome is unknown",
        })
    }
}

impl std::error::Error for MergeDenial {}
