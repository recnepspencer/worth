//! Shared operator and advanced read/write value types owned by
//! `worth-query-runtime` and re-exported by `worth-query-ops`.

use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::num::NonZeroU8;

use worth_authz::BranchProtection;
use worth_id::{BranchId, CommitId, EntityId, Stamp};
use worth_merge::ApprovalDigest;
use worth_query_decl::lowering::{
    Declares, EndRef, Relation, RowSelection, WitnessedProducer, WorthEntity, WorthIndex,
    WorthPairProducer, WorthRelation,
};
use worth_query_decl::{EntityRef, NameStanding};
use worth_query_settle::UndecidedReason;

use crate::Error;

/// A branch whose protection is not open, as governance answers for it
/// whoever may enter it.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProtectedBranch {
    pub branch: BranchId,
    pub name: Option<String>,
    pub protection: BranchProtection,
    pub approval_groups: Vec<(EntityId, NonZeroU8)>,
}

/// Exact signed aggregate of the admitted group after a draft's edits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SignedTotal {
    count: u64,
    sum: i128,
}

impl SignedTotal {
    pub fn new(count: u64, sum: i128) -> Self {
        Self { count, sum }
    }
    pub fn count(&self) -> u64 {
        self.count
    }
    pub fn sum(&self) -> i128 {
        self.sum
    }
}

/// The access path a query ran on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QueryPlan {
    /// A closed spatial probe refined against disclosed source boxes.
    Spatial { index: &'static str },
    /// The ordered index name, or the first query requiring this unique-key probe.
    Ordered { index: &'static str },
    /// Every visible row of the entity was read.
    Scan,
}

/// One live handle, numbered locally in its opening session.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct LiveId(u64);

impl LiveId {
    pub fn new(raw: u64) -> Self {
        Self(raw)
    }
}

/// What a live query has cost, as its principal observes it.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LiveStats {
    pub evaluations: u64,
    pub wakes_delivered: u64,
    pub last_rows_touched: u64,
    pub last_buckets_touched: u64,
    pub fold_work: u64,
    pub used_bulk_rebuild: bool,
}

/// A compare-and-swap on one branch tag slot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TagChange {
    Create(CommitId),
    Move { expected: CommitId, to: CommitId },
    Delete { expected: CommitId },
}

/// Presentation of an authored pick, without ever editing it.
pub enum Picked<T: WorthEntity> {
    Holder(EntityRef<T>),
    Choose(Vec<EntityRef<T>>),
    Gone,
    Cleared,
    Withheld,
}

impl<T: WorthEntity> PartialEq for Picked<T> {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Holder(a), Self::Holder(b)) => a == b,
            (Self::Choose(a), Self::Choose(b)) => a == b,
            (Self::Gone, Self::Gone)
            | (Self::Cleared, Self::Cleared)
            | (Self::Withheld, Self::Withheld) => true,
            _ => false,
        }
    }
}
impl<T: WorthEntity> Eq for Picked<T> {}
impl<T: WorthEntity> std::fmt::Debug for Picked<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Holder(id) => f.debug_tuple("Holder").field(id).finish(),
            Self::Choose(ids) => f.debug_tuple("Choose").field(ids).finish(),
            Self::Gone => f.write_str("Gone"),
            Self::Cleared => f.write_str("Cleared"),
            Self::Withheld => f.write_str("Withheld"),
        }
    }
}

/// One broken authored reference detected on a disclosed owner.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BrokenPick {
    pub row: EntityId,
    pub entity: &'static str,
    pub field: &'static str,
    pub standing: NameStanding,
}

/// One declared relation joining rows of `E` in program `P`.
pub struct WalkRelation<P, E> {
    name: &'static str,
    marker: PhantomData<fn() -> (P, E)>,
}

impl<P, E: WorthEntity> WalkRelation<P, E> {
    pub fn of<R>() -> Self
    where
        R: WorthRelation<From = E, To = E>,
        P: Declares<Relation, R>,
    {
        Self {
            name: R::RELATION.name(),
            marker: PhantomData,
        }
    }

    pub fn name(&self) -> &'static str {
        self.name
    }
}

/// Disclosed adjacency lists sharing one projection per distinct target.
pub struct NeighborBatch<Src, M: RowSelection> {
    by_source: BTreeMap<EntityRef<Src>, Vec<EntityRef<M::Of>>>,
    targets: Vec<EntityRef<M::Of>>,
    values: Vec<M>,
    truncated: bool,
}

impl<Src, M: RowSelection> NeighborBatch<Src, M> {
    pub fn new(
        by_source: BTreeMap<EntityRef<Src>, Vec<EntityRef<M::Of>>>,
        targets: Vec<EntityRef<M::Of>>,
        values: Vec<M>,
        truncated: bool,
    ) -> Self {
        Self {
            by_source,
            targets,
            values,
            truncated,
        }
    }

    pub fn for_source(&self, src: EntityRef<Src>) -> &[EntityRef<M::Of>] {
        self.by_source.get(&src).map_or(&[], Vec::as_slice)
    }

    pub fn into_values(self) -> Vec<M> {
        self.values
    }

    pub fn unique_targets(&self) -> &[EntityRef<M::Of>] {
        &self.targets
    }

    pub fn target(&self, id: EntityRef<M::Of>) -> Option<&M> {
        self.values.get(self.targets.binary_search(&id).ok()?)
    }

    pub fn truncated(&self) -> bool {
        self.truncated
    }
}

/// One undecided coverage gap in a settled read or live settled subscription.
// v2-guard: plain-data
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Gap {
    pub producer: &'static str,
    pub key: Vec<u8>,
    pub reason: UndecidedReason,
}

impl Gap {
    pub fn reason_code(&self) -> &'static str {
        match &self.reason {
            UndecidedReason::Refused(_) => "refused",
            UndecidedReason::Ancestor => "ancestor",
            UndecidedReason::Input => "input",
            UndecidedReason::Cycle => "cycle",
            UndecidedReason::TooDeep => "too_deep",
            UndecidedReason::MissingTerminal => "missing_terminal",
        }
    }

    pub fn refusal<W: WitnessedProducer>(&self) -> Result<Option<W::Refusal>, Error> {
        match &self.reason {
            UndecidedReason::Refused(refusal) if self.producer == W::NAME => {
                Ok(Some(refusal.decode()?))
            }
            UndecidedReason::Refused(_)
            | UndecidedReason::Ancestor
            | UndecidedReason::Input
            | UndecidedReason::Cycle
            | UndecidedReason::TooDeep
            | UndecidedReason::MissingTerminal => Ok(None),
        }
    }
}

/// Selection for settled pair reads.
pub enum PairQuery<W: WorthPairProducer> {
    Left(EndRef<W::Left>),
    Right(EndRef<W::Right>),
    Within {
        end: EndRef<W::Left>,
        clearance: f64,
    },
    Window {
        probe: <W::LeftIndex as WorthIndex>::Probe,
        clearance: f64,
    },
}

/// Published receipt for a signed merge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
// v2-guard: plain-data
pub struct SignedMergeReceipt {
    pub target: BranchId,
    pub commit: CommitId,
    pub stamp: Stamp,
    pub digest: ApprovalDigest,
}

/// Persistent ticket status for a signed merge.
#[derive(Debug)]
pub enum SignedMergeStatus {
    Unused,
    InFlight,
    Published(SignedMergeReceipt),
    Conflict,
    Withheld,
    Indeterminate(Error),
}
