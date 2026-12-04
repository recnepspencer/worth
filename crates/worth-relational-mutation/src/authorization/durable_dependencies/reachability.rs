//! Durable form of maintained-closure reads.
//!
//! A range read is stamped with the SHA-256 of the range's canonical content
//! (each entity with its distance, in order); a pair probe with the distance
//! it found, if any. Re-reading the same entries at another snapshot and
//! comparing decides currentness without the relations behind them: a write
//! that changes reachability changes the closure entries in its own commit.
//! A materialized path's reads are stamped the same way at its principal
//! (descendant) and scope (ancestor) rows.
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::RelationalAuthorizationDependencyDenial as Denial;
use crate::authorization::reachability_index::SelectedReachability as Selected;
use crate::authorization::{
    RelationalAuthorizationReachabilityDependency as Read,
    RelationalAuthorizationReachabilityIndexes,
};
use crate::contracts::identity::data::record_ids::EntityId;
use crate::contracts::indexes::data::definition::DerivedIndexId;
use worth_relational_branch::internal_port::indexes::data::relation_reachability::ReachabilityDirection;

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
            digest: range_digest(selected(closures, index)?, root, direction),
        },
        Read::Pair { index, from, to } => ReachabilityReadDependency::Pair {
            index,
            from,
            to,
            distance: match selected(closures, index)? {
                Selected::Closure(closure) => closure.distance(from, to),
                Selected::Path(path) => path.distance(from, to),
            },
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

fn selected(
    closures: &RelationalAuthorizationReachabilityIndexes,
    index: DerivedIndexId,
) -> Result<Selected<'_>, Denial> {
    closures
        .reachability(index)
        .ok_or(Denial::DependencyUnavailable)
}

/// A closure range: each entity with its distance. A materialized path's
/// principal or scope row: each product vertex (layer, entity) with its
/// distance.
fn range_digest(
    selected: Selected<'_>,
    root: EntityId,
    direction: ReachabilityDirection,
) -> [u8; 32] {
    let mut digest = Sha256::new();
    let entity = |digest: &mut Sha256, entity: EntityId| {
        digest.update(entity.partition_value().to_be_bytes());
        digest.update(entity.local_slot_value().to_be_bytes());
        digest.update(entity.generation_value().to_be_bytes());
    };
    match selected {
        Selected::Closure(closure) => {
            let row = closure.row(root, direction);
            digest.update((row.map_or(0, |row| row.len()) as u64).to_be_bytes());
            for (member, depth) in row.into_iter().flatten() {
                entity(&mut digest, *member);
                digest.update(depth.to_be_bytes());
            }
        }
        Selected::Path(path) => {
            let row = path.row(root, direction);
            digest.update(u64::MAX.to_be_bytes());
            digest.update((row.map_or(0, |row| row.len()) as u64).to_be_bytes());
            for (vertex, depth) in row.into_iter().flatten() {
                digest.update(vertex.layer.to_be_bytes());
                entity(&mut digest, vertex.entity);
                digest.update(depth.to_be_bytes());
            }
        }
    }
    digest.finalize().into()
}
