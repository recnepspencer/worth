//! Durable form of maintained-closure reads.
//!
//! A range read is stamped with the SHA-256 of the range's canonical content
//! (each entity with its distance, in order); a pair probe with the distance
//! it found, if any. Re-reading the same entries at another snapshot and
//! comparing decides currentness without the relations behind them: a write
//! that changes reachability changes the closure entries in its own commit.
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::RelationalAuthorizationDependencyDenial as Denial;
use crate::authorization::{
    RelationalAuthorizationReachabilityDependency as Read,
    RelationalAuthorizationReachabilityIndexes,
};
use crate::contracts::identity::data::record_ids::EntityId;
use crate::contracts::indexes::data::definition::DerivedIndexId;
use worth_relational_branch::internal_port::indexes::data::relation_reachability::{
    ReachabilityDirection, RelationReachabilityIndex,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) enum ReachabilityReadDependency {
    Range {
        index: DerivedIndexId,
        root: EntityId,
        direction: ReachabilityDirection,
        digest: [u8; 32],
    },
    Pair {
        index: DerivedIndexId,
        from: EntityId,
        to: EntityId,
        distance: Option<u32>,
    },
}

impl ReachabilityReadDependency {
    pub(super) const fn index(&self) -> DerivedIndexId {
        match self {
            Self::Range { index, .. } | Self::Pair { index, .. } => *index,
        }
    }
}

/// Stamp one read against the closures selected at a snapshot.
pub(super) fn stamp(
    closures: &RelationalAuthorizationReachabilityIndexes,
    read: Read,
) -> Result<ReachabilityReadDependency, Denial> {
    Ok(match read {
        Read::Range {
            index,
            root,
            direction,
        } => ReachabilityReadDependency::Range {
            index,
            root,
            direction,
            digest: range_digest(closure(closures, index)?, root, direction),
        },
        Read::Pair { index, from, to } => ReachabilityReadDependency::Pair {
            index,
            from,
            to,
            distance: closure(closures, index)?.distance(from, to),
        },
    })
}

/// Re-stamp a retained read at another snapshot's closures.
pub(super) fn restamp(
    closures: &RelationalAuthorizationReachabilityIndexes,
    retained: &ReachabilityReadDependency,
) -> Result<ReachabilityReadDependency, Denial> {
    stamp(
        closures,
        match *retained {
            ReachabilityReadDependency::Range {
                index,
                root,
                direction,
                ..
            } => Read::Range {
                index,
                root,
                direction,
            },
            ReachabilityReadDependency::Pair {
                index, from, to, ..
            } => Read::Pair { index, from, to },
        },
    )
}

fn closure(
    closures: &RelationalAuthorizationReachabilityIndexes,
    index: DerivedIndexId,
) -> Result<&RelationReachabilityIndex, Denial> {
    closures.closure(index).ok_or(Denial::DependencyUnavailable)
}

fn range_digest(
    closure: &RelationReachabilityIndex,
    root: EntityId,
    direction: ReachabilityDirection,
) -> [u8; 32] {
    let mut digest = Sha256::new();
    let row = closure.row(root, direction);
    digest.update((row.map_or(0, |row| row.len()) as u64).to_be_bytes());
    for (entity, depth) in row.into_iter().flatten() {
        digest.update(entity.partition_value().to_be_bytes());
        digest.update(entity.local_slot_value().to_be_bytes());
        digest.update(entity.generation_value().to_be_bytes());
        digest.update(depth.to_be_bytes());
    }
    digest.finalize().into()
}
