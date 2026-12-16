//! Placement decisions for the raw three-way row merge. Only a changed
//! directory can make physical aspect keys disagree about their entity.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::EntityId;

use super::laws::{kept, law_of};
use super::merge::{ConflictKind, MergeConflict, MergeOutcome, MergeSides, Resolutions, Side};
use crate::naming::Record;
use crate::rows::{
    aspect_key, directory_key, Atom, DirectoryRow, RowKey, RowSpace, StoredCell, PRESENCE,
};
use crate::schema::Schema;
use crate::Error;

#[derive(Default)]
pub(super) struct Placements {
    /// A placement conflict is resolved for the directory and bundle together.
    choices: BTreeMap<EntityId, Side>,
    /// Both sides moved to the same cluster. Read the base's field at
    /// its original key so an unchanged field is still unchanged.
    common: BTreeMap<EntityId, u64>,
}

fn placement(rows: &RowSpace, key: &RowKey) -> Result<Option<DirectoryRow>, Error> {
    rows.get(key)?
        .map(|row| DirectoryRow::decode(row.cell()))
        .transpose()
}

impl Placements {
    pub(super) fn decide(
        schema: &Schema,
        sides: &MergeSides<'_>,
        keys: &BTreeSet<RowKey>,
        resolutions: &Resolutions,
        outcome: &mut MergeOutcome,
    ) -> Result<Self, Error> {
        let mut moves = Self::default();
        for key in keys
            .iter()
            .filter(|key| **key == directory_key(key.entity()))
        {
            let entity = key.entity();
            let (Some(target), Some(source)) =
                (placement(sides.target, key)?, placement(sides.source, key)?)
            else {
                continue;
            };
            let (mut target_moved, mut source_moved) = (false, false);
            for base in sides.bases {
                let prior = placement(base, key)?;
                if target == source {
                    if prior.is_some_and(|old| old.cluster != target.cluster) {
                        moves.common.insert(entity, target.cluster);
                    }
                    continue;
                }
                // Bases that each hold a side's own move disagree on where
                // the whole bundle lives, not on each of its rows.
                target_moved |= prior == Some(source);
                source_moved |= prior == Some(target);
                let divided = target_moved && source_moved && target.cluster != source.cluster;
                let conflict = if divided || (prior != Some(target) && prior != Some(source)) {
                    true
                } else if let Some(old) = prior
                    && target.cluster != source.cluster
                {
                    let (stationary, lineage) = if target == old {
                        (sides.target, sides.target_descends)
                    } else {
                        (sides.source, true)
                    };
                    edited(schema, entity, old, base, stationary, lineage)?
                } else {
                    false
                };
                if conflict {
                    let choice = resolutions.choice(key).unwrap_or_else(|| {
                        outcome
                            .conflicts
                            .push(MergeConflict::new(*key, ConflictKind::PlacementConflict));
                        Side::Target
                    });
                    moves.choices.insert(entity, choice);
                    break;
                }
            }
        }
        Ok(moves)
    }

    pub(super) fn choice(&self, key: &RowKey) -> Option<Side> {
        if key.bundled() || *key == directory_key(key.entity()) {
            self.choices.get(&key.entity()).copied()
        } else {
            None
        }
    }

    pub(super) fn base(&self, rows: &RowSpace, key: &RowKey) -> Result<Option<Atom>, Error> {
        let entity = key.entity();
        if self.common.get(&entity) == Some(&key.cluster())
            && let Some(old) = placement(rows, &directory_key(entity))?
        {
            return rows.get(&aspect_key(old, entity, key.aspect()));
        }
        rows.get(key)
    }
}

/// Compare the stationary side with the base, including newly present
/// and removed fields. Output changes alone are settled by their producer.
fn edited(
    schema: &Schema,
    entity: EntityId,
    old: DirectoryRow,
    base: &RowSpace,
    stationary: &RowSpace,
    lineage: bool,
) -> Result<bool, Error> {
    let presence = aspect_key(old, entity, PRESENCE);
    let (before, after) = (base.bundle(&presence)?, stationary.bundle(&presence)?);
    let aspects = before
        .iter()
        .chain(after.iter())
        .flat_map(|bundle| bundle.aspects().iter());
    for &aspect in aspects {
        if aspect == PRESENCE || schema.produces(aspect) {
            continue;
        }
        let law = law_of(schema, &aspect_key(old, entity, aspect));
        let was = before.as_ref().and_then(|bundle| bundle.get(aspect));
        let now = after.as_ref().and_then(|bundle| bundle.get(aspect));
        if !kept(law, &was, &now, lineage) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Scopes on an otherwise identical live name follow the directory
/// decision. A retired holder keeps its own historical scopes. An equal
/// rewrite is not evidence of a scope change.
pub fn only_holder_scopes(
    target: Option<&StoredCell>,
    source: Option<&StoredCell>,
) -> Result<bool, Error> {
    let (Some(target), Some(source)) = (target, source) else {
        return Ok(false);
    };
    if target == source {
        return Ok(false);
    }
    let mut target = Record::decode(target)?;
    let source = Record::decode(source)?;
    target.scopes.clone_from(&source.scopes);
    Ok(target.state.is_live() && target == source)
}
