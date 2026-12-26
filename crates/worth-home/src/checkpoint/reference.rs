//! Canonical branch descriptor on checkpoint media.
use crate::Error;
use worth_id::{BranchId, CommitId, HomeIncarnation};
use worth_relational::InvariantSetDigest;
use worth_relational::{sharing_fields, sharing_of};
use worth_relational::{BranchRef, DurabilityPolicy, Execution};
use worth_value::{ColumnReader, ColumnWriter, Error as ValueError};

pub(super) fn put_reference(
    out: &mut ColumnWriter,
    reference: &BranchRef,
) -> Result<(), ValueError> {
    let (sharing, bits) = sharing_fields(reference.sharing);
    out.write(&reference.id.get())?;
    out.write(&reference.dispatches())?;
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
    out.write(&reference.undo_rewinds)?;
    out.write(&reference.pinned)?;
    out.write(&reference.reconciled.to_bytes())
}

pub(super) fn get_reference(
    input: &mut ColumnReader<'_>,
    incarnation: HomeIncarnation,
) -> Result<BranchRef, Error> {
    let id = BranchId::new(input.read()?);
    // MAIN may be inert only in an isolated manifest, checked by open_manifest.
    let live: bool = input.read()?;
    let execution = if id == worth_relational::MAIN && !live {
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
    let undo_rewinds = input.read()?;
    let pinned = input.read()?;
    let reconciled = InvariantSetDigest::from_bytes(input.read()?);
    Ok(BranchRef {
        id,
        execution,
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
        undo_rewinds,
        gesture: gesture.map(BranchId::new),
        gesture_of: gesture_of.map(BranchId::new),
        pinned,
        reconciled,
    })
}
