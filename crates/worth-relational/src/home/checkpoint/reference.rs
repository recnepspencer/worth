//! Canonical branch descriptor on checkpoint media.
use crate::commit::{sharing_fields, sharing_of};
use crate::git::{BranchRef, DurabilityPolicy, Execution};
use crate::schema::InvariantSetDigest;
use crate::Error;
use worth_id::{BranchId, CommitId, HomeIncarnation};
use worth_value::{ColumnReader, ColumnWriter, Error as ValueError};

pub(super) fn put_reference(
    out: &mut ColumnWriter,
    reference: &BranchRef,
) -> Result<(), ValueError> {
    let (sharing, bits) = sharing_fields(reference.sharing);
    out.write(&reference.id.get())?;
    if let Some(binding) = reference.rollback {
        out.write_tag_u8(2);
        out.write(&binding)?;
    } else {
        out.write(&reference.is_live())?;
    }
    out.write(&reference.incarnation.get())?;
    out.write(&reference.movement_generation)?;
    out.write(&reference.head.to_bytes())?;
    out.write(&(sharing, bits))?;
    out.write(&(reference.durability == DurabilityPolicy::PowerLossDurable))?;
    out.write(&reference.redo_tip.map(|tip| tip.to_bytes()))?;
    out.write(&(reference.undo_group, (reference.clock, reference.rewinds)))?;
    out.write(&(
        reference.gesture.map(BranchId::get),
        reference.gesture_of.map(BranchId::get),
    ))?;
    out.write(&reference.reconciled.to_bytes())
}

pub(super) fn get_reference(
    input: &mut ColumnReader<'_>,
    incarnation: HomeIncarnation,
) -> Result<BranchRef, Error> {
    let id = BranchId::new(input.read()?);
    // MAIN is never a rollback and inert only in an isolated manifest, both
    // checked by open_manifest.
    let (live, rollback) = match input.read_tag_u8()? {
        0 => (false, None),
        1 => (true, None),
        2 => (false, Some(input.read()?)),
        _ => return Err(Error::Corrupt("branch execution")),
    };
    let execution = if id == crate::MAIN && !live {
        Execution::Inert
    } else {
        Execution::checked(id, live)?
    };
    let _written_under: u64 = input.read()?;
    let movement_generation = input.read()?;
    let head = CommitId::from_bytes(input.read()?);
    let (sharing, bits): (u8, u64) = input.read()?;
    let durable: bool = input.read()?;
    let redo_tip: Option<[u8; 32]> = input.read()?;
    let (undo_group, (clock, rewinds)): (u64, (u64, u64)) = input.read()?;
    let (gesture, gesture_of): (Option<u64>, Option<u64>) = input.read()?;
    let reconciled = InvariantSetDigest::from_bytes(input.read()?);
    Ok(BranchRef {
        id,
        execution,
        rollback,
        incarnation,
        movement_generation,
        head,
        sharing: sharing_of(sharing, bits)?,
        durability: if durable {
            DurabilityPolicy::PowerLossDurable
        } else {
            DurabilityPolicy::MemoryOnly
        },
        redo_tip: redo_tip.map(CommitId::from_bytes),
        undo_group,
        clock,
        rewinds,
        gesture: gesture.map(BranchId::new),
        gesture_of: gesture_of.map(BranchId::new),
        reconciled,
    })
}
