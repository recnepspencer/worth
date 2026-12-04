//! The selected World cut owns a verified first-parent navigation directory.

use super::WorldCheckpointImage;
use crate::durability::{
    codec::fields::{number, Emit, Read},
    WorldDurableFrameDenial as Frame, WorldDurableMediumDenial as Medium, WorldMovementRole,
    WorldReadmissionDenial as Denial, WorldRecord,
};
use crate::history::{CheckpointMainlineEntry, MainlineIndex, MainlinePoint, MainlinePredecessor};
use worth_execution::{ExecutionOrderedMap, ExecutionRequest};

pub(super) type CheckpointMainline = ExecutionOrderedMap<u64, CheckpointMainlineEntry>;

pub(super) fn capture(
    image: &WorldCheckpointImage,
    request: &ExecutionRequest<'_, '_>,
) -> Result<CheckpointMainline, Medium> {
    fold(image, request, |_, expected| Ok(expected)).map_err(|cause| match cause {
        Denial::Medium(cause) => cause,
        _ => Medium::Frame(Frame::IdentityMismatch),
    })
}

pub(super) fn write(out: &mut Emit<'_>, rows: &CheckpointMainline) -> Result<(), Frame> {
    number(out, rows.len() as u64)?;
    for (&ordinal, row) in rows {
        number(out, ordinal)?;
        number(out, row.index.depth)?;
        for point in [
            row.index.jump,
            row.index.previous_provenance,
            row.index.last_merge,
        ] {
            match point {
                None => out(&[0])?,
                Some(point) => {
                    out(&[1])?;
                    number(out, point.ordinal)?;
                    number(out, point.depth)?;
                }
            }
        }
    }
    Ok(())
}

pub(super) fn read(
    input: &mut Read<'_>,
    image: &WorldCheckpointImage,
    request: &ExecutionRequest<'_, '_>,
) -> Result<CheckpointMainline, Denial> {
    let count = input.number().map_err(frame)?;
    if image
        .history
        .len()
        .checked_sub(image.retired_history.len())
        .map(|len| len as u64)
        != Some(count)
    {
        return Err(Denial::BranchLineage);
    }
    fold(image, request, |ordinal, expected| {
        if input.number().map_err(frame)? != ordinal {
            return Err(Denial::BranchLineage);
        }
        let index = MainlineIndex {
            depth: input.number().map_err(frame)?,
            jump: point(input)?,
            previous_provenance: point(input)?,
            last_merge: point(input)?,
        };
        if index != expected {
            return Err(Denial::BranchLineage);
        }
        Ok(index)
    })
}

fn point(input: &mut Read<'_>) -> Result<Option<MainlinePoint>, Denial> {
    match input.fixed::<1>().map_err(frame)? {
        [0] => Ok(None),
        [1] => Ok(Some(MainlinePoint {
            ordinal: input.number().map_err(frame)?,
            depth: input.number().map_err(frame)?,
        })),
        _ => Err(frame(Frame::Malformed)),
    }
}

fn frame(cause: Frame) -> Denial {
    Denial::Medium(cause.into())
}

fn fold(
    image: &WorldCheckpointImage,
    request: &ExecutionRequest<'_, '_>,
    mut admit: impl FnMut(u64, MainlineIndex) -> Result<MainlineIndex, Denial>,
) -> Result<CheckpointMainline, Denial> {
    let mut index = CheckpointMainline::default();
    let mut retired = ExecutionOrderedMap::<u64, Option<(u64, u64)>>::default();
    for (identity, head) in &image.history {
        super::framing::charge(request, 1).map_err(Denial::Medium)?;
        let (parent, merges, records_provenance) = match &head.record().record {
            WorldRecord::Branch { .. } => (None, false, false),
            WorldRecord::BranchCreated(created) => {
                (Some(created.intent.source.commit), false, false)
            }
            WorldRecord::OpenAttempt(open) => (
                Some(open.expected.commit),
                open.source
                    .is_some_and(|source| source.role == WorldMovementRole::Merged),
                open.source.is_some(),
            ),
            _ => return Err(Denial::BranchLineage),
        };
        let parent = match parent {
            None => None,
            Some(parent) => match retired.get(&parent.ordinal()) {
                None => Some((parent.ordinal(), 1)),
                Some(None) => None,
                Some(Some((ancestor, distance))) => Some((
                    *ancestor,
                    distance.checked_add(1).ok_or(Denial::BranchLineage)?,
                )),
            },
        };
        let ordinal = identity.ordinal();
        if image.retired_history.contains_key(identity) {
            crate::durability::readmission::insert(&mut retired, &ordinal, &parent, request)?;
            continue;
        }
        let predecessor = match parent {
            None => None,
            Some((ordinal, distance)) => {
                let parent = index.get(&ordinal).ok_or(Denial::MissingPredecessor)?;
                Some(MainlinePredecessor {
                    ordinal,
                    distance,
                    index: parent.index,
                    records_provenance: parent.records_provenance,
                })
            }
        };
        let expected = MainlineIndex::successor(ordinal, merges, predecessor, |at| {
            index.get(&at).map(|row| row.index)
        })
        .ok_or(Denial::BranchLineage)?;
        let admitted = CheckpointMainlineEntry {
            parent,
            records_provenance,
            index: admit(ordinal, expected)?,
        };
        crate::durability::readmission::insert(&mut index, &ordinal, &admitted, request)?;
    }
    Ok(index)
}
