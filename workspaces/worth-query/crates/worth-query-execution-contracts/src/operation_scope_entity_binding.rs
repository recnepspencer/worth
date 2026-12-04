/// Exact identity of one entity (partition, slot, and generation) that an
/// admitted operation was bound to as its principal or scope.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct WorthQueryOperationScopeEntityBinding {
    partition_id: u32,
    local_slot: u64,
    generation: u32,
}

impl WorthQueryOperationScopeEntityBinding {
    pub fn from_entity(entity: worth_relational::facade::identity::EntityId) -> Self {
        Self {
            partition_id: entity.partition_value(),
            local_slot: entity.local_slot_value(),
            generation: entity.generation_value(),
        }
    }

    pub const fn from_recorded_parts(partition_id: u32, local_slot: u64, generation: u32) -> Self {
        Self {
            partition_id,
            local_slot,
            generation,
        }
    }

    pub const fn partition_id(self) -> u32 {
        self.partition_id
    }

    pub const fn local_slot(self) -> u64 {
        self.local_slot
    }

    pub const fn generation(self) -> u32 {
        self.generation
    }
}
