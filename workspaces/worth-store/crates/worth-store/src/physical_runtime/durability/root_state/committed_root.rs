use std::ops::Deref;

use worth_store_physical_format::DurablePhysicalRootManifest;

/// A root generation durable through the WAL: the materialized root below it
/// plus the WAL tail reconstruct it, while its dirty pages and manifest
/// blocks may still be resident awaiting checkpoint flush. Readers see it;
/// nothing that reads media in place of the WAL accepts it.
///
/// The value owns metadata only. Reading the records it selects requires the
/// read protection lease captured with it.
#[derive(Debug)]
pub struct CommittedRoot {
    manifest: DurablePhysicalRootManifest,
    materialized_base_generation: u64,
    pending_deltas: usize,
}

impl CommittedRoot {
    /// The committed root over `materialized_base_generation`, with
    /// `pending_deltas` WAL-first deltas not yet published on media.
    pub(in crate::physical_runtime::durability) fn over_materialized_base(
        manifest: DurablePhysicalRootManifest,
        materialized_base_generation: u64,
        pending_deltas: usize,
    ) -> Self {
        Self {
            manifest,
            materialized_base_generation,
            pending_deltas,
        }
    }

    /// A root already on media read as a committed one: a retained root, or
    /// the committed root when no delta is pending.
    pub(in crate::physical_runtime) fn on_media(manifest: DurablePhysicalRootManifest) -> Self {
        let generation = manifest.generation();
        Self::over_materialized_base(manifest, generation, 0)
    }

    pub const fn generation(&self) -> u64 {
        self.manifest.generation()
    }

    /// The generation of the materialized root this one reconstructs from.
    pub const fn materialized_base_generation(&self) -> u64 {
        self.materialized_base_generation
    }

    /// WAL-first deltas between the materialized base and this root.
    pub const fn pending_deltas(&self) -> usize {
        self.pending_deltas
    }

    pub(in crate::physical_runtime) const fn manifest(&self) -> &DurablePhysicalRootManifest {
        &self.manifest
    }
}

impl Deref for CommittedRoot {
    type Target = DurablePhysicalRootManifest;

    fn deref(&self) -> &Self::Target {
        self.manifest()
    }
}
