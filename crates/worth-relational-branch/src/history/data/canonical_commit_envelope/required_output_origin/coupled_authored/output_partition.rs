//! Exact writer custody for merge admission of an ordinary coupled edit.
use super::{
    CanonicalCoupledParticipant, CanonicalOutputPublication, CanonicalRequiredOutputOrigin,
};
use crate::history::data::{codec_retirement_closure::charge, CodecRetirementClosureStop as Stop};
use crate::transactions::data::primitives::RecordRef;
use serde::{Deserialize, Serialize};
use worth_execution::{ExecutionMemoryReservation, MapKernelContext};
use worth_relational_contracts::internal_port::publication::patch::data::{
    authoritative_patch_envelope::PublishedAuthoritativeRecordPatch, RecordStructuralChange,
};

/// Each target is written by the authored body or one exact participant.
pub type EditWriteOwner = (RecordRef, EditWriter);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum EditWriter {
    Authored,
    Output(u32),
    /// Creation outside the producer's output roster. Only its schema owner
    /// can distinguish a branch-local receipt from an unowned output.
    UnclaimedCreation(u32),
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CanonicalEditOutputPartition {
    writes: Vec<EditWriteOwner>,
    #[serde(skip)]
    _funding: Option<ExecutionMemoryReservation>,
}

impl CanonicalEditOutputPartition {
    pub(crate) fn write_count(&self) -> usize {
        self.writes.len()
    }

    /// Seal the actual Native writer rosters against the applied write targets.
    pub fn from_applied_writes(
        mut writes: Vec<EditWriteOwner>,
        funding: Option<ExecutionMemoryReservation>,
        participants: &[CanonicalCoupledParticipant],
        patch: &[PublishedAuthoritativeRecordPatch],
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<Option<Self>, Stop> {
        charge(
            context,
            search_work(writes.len()).saturating_mul(writes.len()),
        )?;
        writes.sort_unstable();
        writes.dedup();
        if writes.windows(2).any(|pair| pair[0].0 == pair[1].0) {
            return Ok(None);
        }
        let partition = Self {
            writes,
            _funding: funding,
        };
        Ok(partition
            .matches_applied_patch(participants, patch, context)?
            .then_some(partition))
    }

    pub fn producer_writes(&self) -> impl Iterator<Item = (&RecordRef, usize)> {
        self.writes
            .iter()
            .filter_map(|(record, writer)| match writer {
                EditWriter::Output(owner) => Some((record, *owner as usize)),
                _ => None,
            })
    }

    pub(crate) fn authored_relation_writes(&self) -> impl Iterator<Item = &RecordRef> {
        self.writes.iter().filter_map(|(record, writer)| {
            matches!(
                (record, writer),
                (RecordRef::Relation(_), EditWriter::Authored)
            )
            .then_some(record)
        })
    }

    pub(in super::super) fn unclaimed_creations(&self) -> impl Iterator<Item = &RecordRef> {
        self.writes.iter().filter_map(|(record, writer)| {
            matches!(writer, EditWriter::UnclaimedCreation(_)).then_some(record)
        })
    }

    pub(in super::super) fn validate_header(
        &self,
        participants: &[CanonicalCoupledParticipant],
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<(), Stop> {
        charge(context, self.writes.len() + participants.len())?;
        if participants.iter().any(|part| part.retirement.is_some())
            || self.writes.windows(2).any(|pair| pair[0].0 >= pair[1].0)
            || self.writes.iter().any(|(_, writer)| match writer {
                EditWriter::Authored => false,
                EditWriter::Output(owner) | EditWriter::UnclaimedCreation(owner) => {
                    *owner as usize >= participants.len()
                }
            })
        {
            return Err("invalid coupled edit writer partition".into());
        }
        Ok(())
    }

    /// Both live installation and replay check the patch before ownership
    /// completion adds Native-private writes.
    pub fn matches_applied_patch(
        &self,
        participants: &[CanonicalCoupledParticipant],
        patch: &[PublishedAuthoritativeRecordPatch],
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<bool, Stop> {
        if self.writes.len() != patch.len() {
            return Ok(false);
        }
        for changed in patch {
            charge(context, search_work(self.writes.len()))?;
            let Ok(position) = self
                .writes
                .binary_search_by(|(record, _)| record.cmp(&changed.target))
            else {
                return Ok(false);
            };
            match self.writes[position].1 {
                EditWriter::Authored => {
                    charge(context, participants.len())?;
                    for part in participants {
                        if contains(&part.origin, &changed.target, context)? {
                            return Ok(false);
                        }
                    }
                }
                EditWriter::UnclaimedCreation(_) => {
                    if !matches!(changed.target, RecordRef::Entity(_))
                        || changed.structural_change != RecordStructuralChange::Created
                    {
                        return Ok(false);
                    }
                }
                EditWriter::Output(owner) => {
                    let Some(part) = participants.get(owner as usize) else {
                        return Ok(false);
                    };
                    let origin = &part.origin;
                    if !contains(origin, &changed.target, context)?
                        && !(matches!(
                            origin.publication,
                            CanonicalOutputPublication::Preserve { .. }
                        ) && matches!(changed.target, RecordRef::Relation(_))
                            && matches!(
                                changed.structural_change,
                                RecordStructuralChange::Deleted
                                    | RecordStructuralChange::RetainedForAudit
                            ))
                    {
                        return Ok(false);
                    }
                }
            }
        }
        Ok(true)
    }
}

pub fn contains(
    origin: &CanonicalRequiredOutputOrigin,
    record: &RecordRef,
    context: &mut MapKernelContext<'_, '_>,
) -> Result<bool, Stop> {
    let present = match record {
        RecordRef::Entity(id) => {
            charge(context, search_work(origin.outputs.len()))?;
            origin.outputs.binary_search(id).is_ok()
        }
        RecordRef::Relation(id) => {
            charge(context, search_work(origin.relations.len()))?;
            origin
                .relations
                .binary_search_by_key(id, |edge| edge.id)
                .is_ok()
        }
    };
    Ok(present)
}

fn search_work(len: usize) -> usize {
    (usize::BITS - len.leading_zeros()) as usize + 1
}

impl PartialEq for CanonicalEditOutputPartition {
    fn eq(&self, other: &Self) -> bool {
        self.writes == other.writes
    }
}
impl Eq for CanonicalEditOutputPartition {}
