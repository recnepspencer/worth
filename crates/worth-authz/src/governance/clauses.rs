//! Declaration-time approval requirements for actions and merges.

use crate::{Ability, Rights};
use std::num::NonZeroU8;
use worth_id::EntityId;

/// Approval requirements for a merge or action.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum QuorumExpr {
    /// Every clause holds.
    All(&'static [QuorumExpr]),
    /// Allocate each signer to at most one required slot across these
    /// thresholds. Nest inside All or Any to combine with other rules.
    AllDistinct(&'static [ApprovalClause]),
    /// Approvers must hold Approve and belong to this group on the target.
    Group {
        count: NonZeroU8,
        group: EntityId,
        distinct_from_authors: bool,
    },
    /// All group thresholds installed on the target branch. An unconfigured
    /// branch refuses. Distinct signers cannot fill two groups' slots.
    BranchGroups {
        distinct_signers: bool,
        distinct_from_authors: bool,
    },
    /// At least one clause holds; an empty list never does.
    Any(&'static [QuorumExpr]),
    /// At least `count` counted approvers hold `ability` on the target
    /// branch; with `distinct_from_authors`, none of them authored a
    /// part of the subject.
    AtLeast {
        count: NonZeroU8,
        ability: Ability,
        distinct_from_authors: bool,
    },
}

/// A single threshold in an all-distinct allocation. Only leaves can
/// demand slots, so there is no ambiguity about nested alternatives.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ApprovalClause {
    pub(super) count: NonZeroU8,
    pub(super) ability: Ability,
    pub(super) group: Option<EntityId>,
    pub(super) separate: bool,
}

impl ApprovalClause {
    pub const fn ability(count: NonZeroU8, ability: Ability, distinct_from_authors: bool) -> Self {
        Self {
            count,
            ability,
            group: None,
            separate: distinct_from_authors,
        }
    }

    pub const fn group(count: NonZeroU8, group: EntityId, distinct_from_authors: bool) -> Self {
        Self {
            group: Some(group),
            ..Self::ability(count, Ability::Approve, distinct_from_authors)
        }
    }
}

impl QuorumExpr {
    /// Every ability that qualifies a principal for at least one clause.
    pub fn abilities(self) -> Rights {
        match self {
            Self::AllDistinct(clauses) => {
                clauses.iter().fold(Rights::NONE, |r, c| r.with(c.ability))
            }
            Self::Group { .. } | Self::BranchGroups { .. } => Rights::NONE.with(Ability::Approve),
            Self::AtLeast { ability, .. } => Rights::NONE.with(ability),
            Self::All(clauses) | Self::Any(clauses) => {
                clauses.iter().fold(Rights::NONE, |rights, clause| {
                    rights.union(clause.abilities())
                })
            }
        }
    }

    /// Whether every way to meet the quorum requires a counted voter.
    /// A merge never counts its lander. Empty conjunctions need no vote,
    /// and an empty alternative provides no approval requirement.
    pub fn requires_voter(self) -> bool {
        match self {
            Self::AtLeast { .. } | Self::Group { .. } | Self::BranchGroups { .. } => true,
            Self::AllDistinct(clauses) => !clauses.is_empty(),
            Self::All(clauses) => clauses.iter().any(|q| q.requires_voter()),
            Self::Any(clauses) => !clauses.is_empty() && clauses.iter().all(|q| q.requires_voter()),
        }
    }

    /// Whether this rule needs the subject's commit authors.
    pub fn separates_authors(self) -> bool {
        match self {
            Self::AllDistinct(clauses) => clauses.iter().any(|c| c.separate),
            Self::Group {
                distinct_from_authors,
                ..
            }
            | Self::BranchGroups {
                distinct_from_authors,
                ..
            }
            | Self::AtLeast {
                distinct_from_authors,
                ..
            } => distinct_from_authors,
            Self::All(clauses) | Self::Any(clauses) => {
                clauses.iter().any(|clause| clause.separates_authors())
            }
        }
    }
}
