use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FrameSlotId(u32);

#[derive(Debug)]
struct FrameSlot {
    coordinate: RecordFrameCoordinate,
    frame: FrameEntry,
}

/// The staging index reserves fixed slots for bounded checkpoint scans.
/// Complete staged artifacts share their exact coordinate's slot.
#[derive(Debug)]
pub(super) struct FrameTable {
    exact_index: HashMap<RecordFrameCoordinate, FrameSlotId>,
    artifact_index: HashMap<RecordArtifactFile, FrameSlotId>,
    slots: Vec<Option<FrameSlot>>,
    free_slots: Vec<FrameSlotId>,
}

impl FrameTable {
    pub(super) fn coordinate_at(&self, slot: usize) -> Option<RecordFrameCoordinate> {
        Some(self.slots.get(slot)?.as_ref()?.coordinate)
    }

    /// Requested slot capacity with conservative modeled index charges.
    pub(super) fn minimum_accounted_metadata_bytes(frame_count: usize) -> Option<usize> {
        frame_count
            .checked_mul(modeled_exact_index_charge_bytes())
            .and_then(|exact| {
                frame_count
                    .checked_mul(modeled_artifact_index_charge_bytes())
                    .and_then(|bounded| exact.checked_add(bounded))
            })
            .and_then(|bytes| {
                frame_count
                    .checked_mul(std::mem::size_of::<Option<FrameSlot>>())
                    .and_then(|slots| bytes.checked_add(slots))
            })
            .and_then(|bytes| {
                frame_count
                    .checked_mul(std::mem::size_of::<FrameSlotId>())
                    .and_then(|free| bytes.checked_add(free))
            })
    }

    pub(super) fn open(frame_count: usize) -> Result<Self, PhysicalResidencyDenial> {
        let mut exact_index = HashMap::new();
        exact_index
            .try_reserve(frame_count)
            .map_err(|_| PhysicalResidencyDenial::AllocationFailed)?;
        let mut artifact_index = HashMap::new();
        artifact_index
            .try_reserve(frame_count)
            .map_err(|_| PhysicalResidencyDenial::AllocationFailed)?;
        let mut slots = Vec::new();
        slots
            .try_reserve_exact(frame_count)
            .map_err(|_| PhysicalResidencyDenial::AllocationFailed)?;
        slots.resize_with(frame_count, || None);
        let mut free_slots = Vec::new();
        free_slots
            .try_reserve_exact(frame_count)
            .map_err(|_| PhysicalResidencyDenial::AllocationFailed)?;
        for index in (0..frame_count).rev() {
            free_slots.push(FrameSlotId(
                u32::try_from(index).map_err(|_| PhysicalResidencyDenial::AllocationFailed)?,
            ));
        }
        Ok(Self {
            exact_index,
            artifact_index,
            slots,
            free_slots,
        })
    }

    /// Actual vector capacities plus conservative modeled HashMap slot charges.
    /// HashMap allocation geometry is intentionally not claimed to be exact.
    pub(super) fn accounted_metadata_bytes(&self) -> Option<usize> {
        self.exact_index
            .capacity()
            .checked_mul(modeled_exact_index_charge_bytes())
            .and_then(|exact| {
                self.artifact_index
                    .capacity()
                    .checked_mul(modeled_artifact_index_charge_bytes())
                    .and_then(|bounded| exact.checked_add(bounded))
            })
            .and_then(|bytes| {
                self.slots
                    .capacity()
                    .checked_mul(std::mem::size_of::<Option<FrameSlot>>())
                    .and_then(|slots| bytes.checked_add(slots))
            })
            .and_then(|bytes| {
                self.free_slots
                    .capacity()
                    .checked_mul(std::mem::size_of::<FrameSlotId>())
                    .and_then(|free| bytes.checked_add(free))
            })
    }

    pub(super) fn get(&self, coordinate: &RecordFrameCoordinate) -> Option<&FrameEntry> {
        Some(&self.slot(*self.exact_index.get(coordinate)?).frame)
    }

    pub(super) fn get_mut(
        &mut self,
        coordinate: &RecordFrameCoordinate,
    ) -> Option<&mut FrameEntry> {
        let id = *self.exact_index.get(coordinate)?;
        Some(&mut self.slot_mut(id).frame)
    }

    pub(super) fn staged_coordinate(
        &self,
        artifact: RecordArtifactFile,
    ) -> Option<RecordFrameCoordinate> {
        Some(self.slot(*self.artifact_index.get(&artifact)?).coordinate)
    }

    pub(super) fn contains_artifact_alias(&self, artifact: RecordArtifactFile) -> bool {
        self.artifact_index.contains_key(&artifact)
    }

    pub(super) fn values_mut(&mut self) -> impl Iterator<Item = &mut FrameEntry> {
        self.slots.iter_mut().flatten().map(|slot| &mut slot.frame)
    }

    pub(super) fn slot_count(&self) -> usize {
        self.slots.len()
    }

    pub(super) fn resident_entries_from(
        &self,
        start: usize,
    ) -> impl Iterator<Item = (usize, RecordFrameCoordinate, &FrameEntry)> {
        self.slots
            .iter()
            .enumerate()
            .skip(start)
            .filter_map(|(index, slot)| {
                let slot = slot.as_ref()?;
                matches!(slot.frame.state, FrameState::Resident(_)).then_some((
                    index,
                    slot.coordinate,
                    &slot.frame,
                ))
            })
    }

    pub(super) fn insert(
        &mut self,
        coordinate: RecordFrameCoordinate,
        frame: FrameEntry,
    ) -> Option<FrameEntry> {
        if let Some(existing) = self.get_mut(&coordinate) {
            return Some(std::mem::replace(existing, frame));
        }
        let complete_artifact = frame.artifact_posture != FrameArtifactPosture::Fragment;
        let id = self.claim_slot(FrameSlot { coordinate, frame });
        assert!(
            self.exact_index.insert(coordinate, id).is_none(),
            "an absent exact coordinate cannot replace an index"
        );
        if complete_artifact {
            assert!(
                self.artifact_index
                    .insert(coordinate.artifact(), id)
                    .is_none(),
                "a complete candidate requires an absent artifact identity"
            );
        }
        None
    }

    pub(super) fn remove(&mut self, coordinate: &RecordFrameCoordinate) -> Option<FrameEntry> {
        let id = self.exact_index.remove(coordinate)?;
        if self.artifact_index.get(&coordinate.artifact()) == Some(&id) {
            self.artifact_index.remove(&coordinate.artifact());
        }
        Some(self.release_slot(id).frame)
    }

    fn claim_slot(&mut self, slot: FrameSlot) -> FrameSlotId {
        let id = self
            .free_slots
            .pop()
            .expect("frame accounting reserves one preallocated table slot");
        let target = self
            .slots
            .get_mut(id.0 as usize)
            .expect("a frame slot identity is in bounds");
        assert!(target.is_none(), "a free frame slot is empty");
        *target = Some(slot);
        id
    }

    fn release_slot(&mut self, id: FrameSlotId) -> FrameSlot {
        let slot = self
            .slots
            .get_mut(id.0 as usize)
            .and_then(Option::take)
            .expect("an indexed frame slot is occupied");
        self.free_slots.push(id);
        slot
    }

    fn slot(&self, id: FrameSlotId) -> &FrameSlot {
        self.slots[id.0 as usize]
            .as_ref()
            .expect("an indexed frame slot is occupied")
    }

    fn slot_mut(&mut self, id: FrameSlotId) -> &mut FrameSlot {
        self.slots[id.0 as usize]
            .as_mut()
            .expect("an indexed frame slot is occupied")
    }
}

fn modeled_exact_index_charge_bytes() -> usize {
    std::mem::size_of::<RecordFrameCoordinate>()
        .saturating_add(std::mem::size_of::<FrameSlotId>())
        .saturating_add(32)
}

fn modeled_artifact_index_charge_bytes() -> usize {
    std::mem::size_of::<RecordArtifactFile>()
        .saturating_add(std::mem::size_of::<FrameSlotId>())
        .saturating_add(32)
}
