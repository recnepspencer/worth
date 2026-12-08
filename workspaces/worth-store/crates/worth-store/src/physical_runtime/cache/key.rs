use std::hash::{DefaultHasher, Hash, Hasher};

use worth_store_physical_format::{
    ExtentAllocationGeneration, ExtentArenaId, ExtentArenaRange, RecordArtifactFile,
    RecordFrameCoordinate,
};

use super::generation_guard::{frame_lookup_matches, GuardGeneration, GuardIdentity, GuardRange};
use super::SHARD_COUNT;

/// Canonical starting address within one store incarnation. The allocation
/// owner advances each affected range (or non-extent address) before issuing
/// reads for reused bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::physical_runtime) struct FrameAddress {
    artifact: RecordArtifactFile,
    offset: u64,
}

impl FrameAddress {
    pub(in crate::physical_runtime) const fn at(artifact: RecordArtifactFile, offset: u64) -> Self {
        Self { artifact, offset }
    }

    pub(super) fn shard_index(self) -> usize {
        // All generations and lengths at one address must contend on the same shard.
        let mut hash = DefaultHasher::new();
        self.hash(&mut hash);
        (hash.finish() as usize) % SHARD_COUNT
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) struct FrameKey {
    coordinate: RecordFrameCoordinate,
    generation: ExtentAllocationGeneration,
    complete_artifact: bool,
}

impl FrameKey {
    pub(in crate::physical_runtime) const fn new(
        coordinate: RecordFrameCoordinate,
        generation: ExtentAllocationGeneration,
    ) -> Self {
        Self {
            coordinate,
            generation,
            complete_artifact: false,
        }
    }

    pub(in crate::physical_runtime) fn for_complete_artifact(mut self) -> Self {
        self.complete_artifact = self.coordinate.offset() == 0 && self.extent_range().is_none();
        self
    }

    pub(super) const fn is_complete_artifact(self) -> bool {
        self.complete_artifact
    }

    pub(super) const fn coordinate(self) -> RecordFrameCoordinate {
        self.coordinate
    }

    pub(in crate::physical_runtime) const fn address(self) -> FrameAddress {
        FrameAddress {
            artifact: self.coordinate.artifact(),
            offset: self.coordinate.offset(),
        }
    }

    pub(super) fn extent_range(self) -> Option<ExtentArenaRange> {
        let RecordArtifactFile::ExtentArena { arena } = self.coordinate.artifact() else {
            return None;
        };
        ExtentArenaRange::new(
            ExtentArenaId::new(arena)?,
            self.coordinate.offset(),
            u64::from(self.coordinate.length()),
        )
    }

    pub(super) const fn index_key(self) -> (FrameAddress, u32) {
        (self.address(), self.coordinate.length())
    }

    pub(super) const fn byte_len(self) -> usize {
        self.coordinate.length() as usize
    }

    pub(super) const fn generation(self) -> ExtentAllocationGeneration {
        self.generation
    }

    pub(super) fn matches(self, request: Self) -> bool {
        self.address().artifact == request.address().artifact
            && frame_lookup_matches(
                GuardIdentity {
                    range: self.guard_range(),
                    generation: guard_generation(self.generation),
                },
                request.guard_range(),
                guard_generation(request.generation),
            )
    }

    pub(super) fn matches_generation(self, generation: ExtentAllocationGeneration) -> bool {
        self.matches(Self::new(self.coordinate, generation))
    }

    const fn guard_range(self) -> GuardRange {
        let arena = match self.coordinate.artifact() {
            RecordArtifactFile::ExtentArena { arena } => arena,
            _ => 0,
        };
        GuardRange {
            arena,
            offset: self.coordinate.offset(),
            length: self.coordinate.length() as u64,
        }
    }
}

pub(super) const fn guard_range_from_extent(range: ExtentArenaRange) -> GuardRange {
    GuardRange {
        arena: range.arena().get(),
        offset: range.offset(),
        length: range.length(),
    }
}

pub(super) const fn guard_generation(generation: ExtentAllocationGeneration) -> GuardGeneration {
    GuardGeneration {
        root: generation.root_publication_generation(),
        seq: generation.extent_fence_seq(),
    }
}

pub(super) fn physical_generation(generation: GuardGeneration) -> ExtentAllocationGeneration {
    ExtentAllocationGeneration::at_durable_barrier(generation.root, generation.seq)
        .unwrap_or(ExtentAllocationGeneration::OPENED)
}
