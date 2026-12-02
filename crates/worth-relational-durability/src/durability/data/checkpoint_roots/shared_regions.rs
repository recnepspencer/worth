//! `CHK28` root roster grammar: each distinct region is written once, and a
//! root names its regions by position in that table.
//!
//! The retained roots of one branch (its head and the commits its undo window
//! keeps) share almost every region, so writing each root's regions in full
//! made the roster cost roots × regions. The table makes it the distinct
//! regions plus one index per region a root holds.
//!
//! The encoding is canonical: the table lists regions in first-reference
//! order, holds each region once and holds nothing no root references.
//! Decoding refuses any other table, so one roster has exactly one encoding.
use std::collections::HashMap;

use serde::de::Error as _;
use serde::ser::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use worth_relational_branch::internal_port::branch::basis_descriptor::RelationalBranchBasisDescriptor;
use worth_relational_contracts::internal_port::history::data::coordinates::CommitId;
use worth_relational_storage::internal_port::storage::data::checkpoint_region::RelationalCheckpointRegion;

use super::RelationalCheckpointRoot;
use crate::durability::data::RelationalCheckpointContent;

/// What identifies a region well enough to look for its equal.
type RegionKey = (u32, [u8; 32]);

fn key(region: &RelationalCheckpointRegion) -> RegionKey {
    (region.partition_id.0, region.content_digest)
}

#[derive(Serialize)]
#[serde(rename = "CheckpointRoots")]
struct RosterView<'a> {
    regions: Vec<&'a RelationalCheckpointRegion>,
    roots: Vec<RootView<'a>>,
}

#[derive(Serialize)]
#[serde(rename = "RootData")]
struct RootView<'a> {
    commit_id: &'a CommitId,
    recorded_components: &'a [RelationalBranchBasisDescriptor],
    schema_carrier_digest: &'a [u8; 32],
    regions: Vec<u32>,
    content: &'a [RelationalCheckpointContent],
}

#[derive(Deserialize)]
#[serde(rename = "CheckpointRoots", deny_unknown_fields)]
struct RosterWire {
    regions: Vec<RelationalCheckpointRegion>,
    roots: Vec<RootWire>,
}

#[derive(Deserialize)]
#[serde(rename = "RootData", deny_unknown_fields)]
struct RootWire {
    commit_id: CommitId,
    recorded_components: Vec<RelationalBranchBasisDescriptor>,
    schema_carrier_digest: [u8; 32],
    regions: Vec<u32>,
    content: Vec<RelationalCheckpointContent>,
}

/// The distinct regions of a roster, in first-reference order, and the
/// positions each root's regions take in that table. The roster's wire form
/// and the checkpoint admission image's root directory both write it.
pub(crate) struct SharedRegionTable<'a> {
    pub(crate) regions: Vec<&'a RelationalCheckpointRegion>,
    pub(crate) indexes: Vec<Vec<u32>>,
}

/// The canonical [`SharedRegionTable`] of `roots`, or `None` when it holds
/// more regions than a `u32` position names.
///
/// Complexity: O(total regions) expected; an equal-key candidate is compared
/// in full, and equal keys name equal regions in every capture.
pub(crate) fn shared_region_table(
    roots: &[RelationalCheckpointRoot],
) -> Option<SharedRegionTable<'_>> {
    let mut regions: Vec<&RelationalCheckpointRegion> = Vec::new();
    let mut slots: HashMap<RegionKey, Vec<u32>> = HashMap::new();
    let mut indexes = Vec::with_capacity(roots.len());
    for root in roots {
        let mut positions = Vec::with_capacity(root.regions.len());
        for region in &root.regions {
            let candidates = slots.entry(key(region)).or_default();
            let found = candidates
                .iter()
                .copied()
                .find(|index| regions[*index as usize] == region);
            let index = match found {
                Some(index) => index,
                None => {
                    let index = u32::try_from(regions.len()).ok()?;
                    regions.push(region);
                    candidates.push(index);
                    index
                }
            };
            positions.push(index);
        }
        indexes.push(positions);
    }
    Some(SharedRegionTable { regions, indexes })
}

/// Write `roots` with each distinct region once.
pub(super) fn serialize<S: Serializer>(
    roots: &[RelationalCheckpointRoot],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let table = shared_region_table(roots)
        .ok_or_else(|| S::Error::custom("checkpoint region table overflow"))?;
    let views = roots
        .iter()
        .zip(table.indexes)
        .map(|(root, regions)| RootView {
            commit_id: &root.commit_id,
            recorded_components: &root.recorded_components,
            schema_carrier_digest: &root.schema_carrier_digest,
            regions,
            content: &root.content,
        })
        .collect();
    RosterView {
        regions: table.regions,
        roots: views,
    }
    .serialize(serializer)
}

/// Read a roster written by [`serialize`], refusing a non-canonical table.
pub(super) fn deserialize<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<RelationalCheckpointRoot>, D::Error> {
    let wire = RosterWire::deserialize(deserializer)?;
    let mut distinct: HashMap<RegionKey, Vec<usize>> = HashMap::new();
    for (index, region) in wire.regions.iter().enumerate() {
        let equals = distinct.entry(key(region)).or_default();
        if equals.iter().any(|other| wire.regions[*other] == *region) {
            return Err(D::Error::custom("checkpoint region table repeats a region"));
        }
        equals.push(index);
    }
    let mut introduced = 0usize;
    let mut roots = Vec::with_capacity(wire.roots.len());
    for root in wire.roots {
        let mut regions = Vec::with_capacity(root.regions.len());
        for index in root.regions {
            let index = index as usize;
            if index >= wire.regions.len() {
                return Err(D::Error::custom("checkpoint root names a missing region"));
            }
            if index == introduced {
                introduced += 1;
            } else if index > introduced {
                return Err(D::Error::custom(
                    "checkpoint region table is not in first-reference order",
                ));
            }
            regions.push(wire.regions[index].clone());
        }
        roots.push(RelationalCheckpointRoot::from_ordinary_parts(
            root.commit_id,
            root.recorded_components,
            root.schema_carrier_digest,
            regions,
            root.content,
        ));
    }
    if introduced != wire.regions.len() {
        return Err(D::Error::custom(
            "checkpoint region table holds a region no root references",
        ));
    }
    Ok(roots)
}
