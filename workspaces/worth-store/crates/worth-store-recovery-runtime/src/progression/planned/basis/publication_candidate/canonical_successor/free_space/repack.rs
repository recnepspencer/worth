//! The free-space publishing step's packed rebuild, taken when the path-copied
//! rewrite would not land at the packed height for the final entry count. It
//! streams the final entries into full leaves from the selected frontier and
//! writes each branch as soon as its level fills, so blocks are allocated in
//! the order the publishing step's packed writer allocates them.
use worth_store_physical_format::{FreeSpaceBlockReference, RecordFreeSpaceManifestEntry};

use super::super::super::CandidateBuildDenial;
use super::Planner;
use crate::progression::planned::PlanningResidentAllowance;

/// Writes `entries` packed and returns the root.
pub(super) fn write(
    planner: &mut Planner<'_, '_>,
    entries: &[RecordFreeSpaceManifestEntry],
) -> Result<Option<FreeSpaceBlockReference>, CandidateBuildDenial> {
    let capacity = usize::from(planner.capacity);
    let level = worth_store_physical_format::required_tree_level(
        u64::try_from(entries.len()).map_err(|_| CandidateBuildDenial::Invalid)?,
        planner.capacity,
    )
    .unwrap_or(0);
    let slots = usize::from(level)
        .checked_add(2)
        .ok_or(CandidateBuildDenial::Invalid)?;
    let mut pending = planner
        .allowance
        .reserve::<Vec<FreeSpaceBlockReference>>(slots)?;
    for _ in 0..slots {
        let references = planner
            .allowance
            .reserve::<FreeSpaceBlockReference>(capacity)?;
        pending.push(references);
    }
    let mut packed = Packed {
        planner,
        pending,
        capacity,
    };
    for chunk in entries.chunks(capacity) {
        let leaf = packed.planner.write_leaf(chunk)?;
        packed.push(0, leaf)?;
    }
    let root = packed.finish()?;
    let Packed {
        planner, pending, ..
    } = packed;
    let mut bytes = PlanningResidentAllowance::vector_bytes(&pending)?;
    for references in &pending {
        bytes = bytes
            .checked_add(PlanningResidentAllowance::vector_bytes(references)?)
            .ok_or(CandidateBuildDenial::Invalid)?;
    }
    drop(pending);
    planner.allowance.release(bytes);
    Ok(root)
}

struct Packed<'p, 'a, 'observed> {
    planner: &'p mut Planner<'a, 'observed>,
    /// Each level's references not yet under a branch.
    pending: Vec<Vec<FreeSpaceBlockReference>>,
    capacity: usize,
}

impl Packed<'_, '_, '_> {
    fn push(
        &mut self,
        level: usize,
        reference: FreeSpaceBlockReference,
    ) -> Result<(), CandidateBuildDenial> {
        let pending = self
            .pending
            .get_mut(level)
            .ok_or(CandidateBuildDenial::Invalid)?;
        pending.push(reference);
        if pending.len() == self.capacity {
            self.flush(level)?;
        }
        Ok(())
    }

    fn flush(&mut self, level: usize) -> Result<(), CandidateBuildDenial> {
        let pending = self
            .pending
            .get_mut(level)
            .ok_or(CandidateBuildDenial::Invalid)?;
        if pending.is_empty() {
            return Ok(());
        }
        let branch = self.planner.write_branch(pending)?;
        pending.clear();
        self.push(level + 1, branch)
    }

    /// Branches the lowest open level until one reference remains.
    fn finish(&mut self) -> Result<Option<FreeSpaceBlockReference>, CandidateBuildDenial> {
        loop {
            let total = self.pending.iter().map(Vec::len).sum::<usize>();
            if total == 0 {
                return Ok(None);
            }
            if total == 1 {
                return Ok(self.pending.iter_mut().find_map(Vec::pop));
            }
            let level = self
                .pending
                .iter()
                .position(|references| !references.is_empty())
                .ok_or(CandidateBuildDenial::Invalid)?;
            self.flush(level)?;
        }
    }
}
