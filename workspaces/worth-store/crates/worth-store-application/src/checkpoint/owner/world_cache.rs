//! Verified World checkpoint section cache keyed by exact anchor identity.
use super::HomeCheckpointOwner;
use worth_execution::{ExecutionImmutableBytes, ExecutionRequest, ExecutionRequestArrayBuilder};

#[derive(Clone)]
pub(crate) struct CachedWorldSection {
    generation: u64,
    payload_bytes: u64,
    payload_sha256: [u8; 32],
    world: ExecutionImmutableBytes,
}

impl CachedWorldSection {
    pub(crate) fn matches(&self, generation: u64, payload_bytes: u64, sha256: [u8; 32]) -> bool {
        self.generation == generation
            && self.payload_bytes == payload_bytes
            && self.payload_sha256 == sha256
    }

    pub(crate) fn region(&self) -> (ExecutionImmutableBytes, std::ops::Range<usize>) {
        (self.world.clone(), 0..self.world.len())
    }
}

impl HomeCheckpointOwner {
    pub(crate) fn cache_verified_world_section(
        &self,
        manifest: &crate::checkpoint::SelectedHomeManifest,
        request: &ExecutionRequest<'_, '_>,
    ) {
        let world_slice = manifest.world();
        let Ok(mut builder) = ExecutionRequestArrayBuilder::allocate(*request, world_slice.len())
        else {
            return;
        };
        if builder.extend_from_slice(world_slice).is_err() {
            return;
        }
        let Ok(world) = builder.seal().map(|a| a.into_immutable_bytes()) else {
            return;
        };
        let version = manifest.version();
        *self
            .world_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(CachedWorldSection {
            generation: version.generation(),
            payload_bytes: version.payload_bytes(),
            payload_sha256: version.payload_sha256(),
            world,
        });
    }

    pub(crate) fn cached_world_section(&self) -> Option<CachedWorldSection> {
        self.world_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}
