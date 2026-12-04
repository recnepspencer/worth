//! The root that created each displaceable artifact.
//!
//! A segment generation file is created as its segment's inline tail, an
//! extent generation by the publication that places it, and an arena by the
//! root whose free-space frontier first counts it. No root older than that
//! birth reads the artifact, so a displaced artifact's reach window starts
//! there: a pin on an older root never holds its bytes. An unknown birth (the
//! bounded maps forgot it, or reopen did not see it) is zero, which protects
//! every root at or below the artifact's source root.

use std::collections::BTreeMap;

use worth_store_physical_format::{DurableFreeSpaceManifestHeader, DurablePhysicalRootManifest};

use super::{PhysicalCurrentRootOwner, PhysicalCurrentRootState};
use crate::physical_runtime::durability::RetiredArtifact;

/// The most births kept per artifact kind; the oldest are forgotten first.
const LIMIT: usize = 1 << 16;

fn insert_first<K: Ord>(births: &mut BTreeMap<K, u64>, key: K, root: u64) {
    if births.contains_key(&key) {
        return;
    }
    while births.len() >= LIMIT {
        births.pop_first();
    }
    births.insert(key, root);
}

#[derive(Debug, Default)]
pub(super) struct ArtifactBirths {
    segments: BTreeMap<(u64, u64), u64>,
    extents: BTreeMap<(u64, u64), u64>,
    arenas: BTreeMap<u64, u64>,
}

impl ArtifactBirths {
    /// Records `root`'s tail generation if no earlier root created it.
    fn note_root(&mut self, root: &DurablePhysicalRootManifest) {
        if let Some(tail) = root.last_inline_segment() {
            let key = (tail.segment_id().get(), tail.generation().get());
            insert_first(&mut self.segments, key, root.generation());
        }
    }

    /// Records every arena `free` counts that `previous` did not.
    fn note_arenas(&mut self, previous: u64, free: &DurableFreeSpaceManifestHeader, root: u64) {
        for arena in previous..free.next_arena() {
            insert_first(&mut self.arenas, arena, root);
        }
    }

    /// The birth root of a displaced artifact, zero when unknown.
    pub(super) fn born(&self, artifact: RetiredArtifact) -> u64 {
        let born = match artifact {
            RetiredArtifact::Segment {
                segment,
                generation,
            } => self.segments.get(&(segment, generation)),
            RetiredArtifact::Extent {
                extent, generation, ..
            } => self.extents.get(&(extent, generation)),
            RetiredArtifact::Arena { arena, .. } => self.arenas.get(&arena),
        };
        born.copied().unwrap_or(0)
    }
}

impl PhysicalCurrentRootState {
    /// Every root publication passes here so artifact births are known.
    pub(super) fn select_current(
        &mut self,
        root: DurablePhysicalRootManifest,
        free: DurableFreeSpaceManifestHeader,
    ) {
        assert!(
            self.committed_root_published(),
            "a published root never replaces unpublished committed deltas"
        );
        self.durable_root = root.clone();
        self.select_committed(root, free);
    }

    /// Advances the committed root only; the durable root stays published.
    pub(super) fn select_committed(
        &mut self,
        root: DurablePhysicalRootManifest,
        free: DurableFreeSpaceManifestHeader,
    ) {
        self.artifact_births.note_root(&root);
        let previous = self.free_space.next_arena();
        self.artifact_births
            .note_arenas(previous, &free, root.generation());
        let anchors = root.record_anchors();
        let changed_anchors = anchors != self.current_root.record_anchors();
        self.current_root = root;
        self.free_space = free;
        if changed_anchors {
            self.record_anchor_snapshot
                .store(std::sync::Arc::new(anchors));
        }
    }
}

impl PhysicalCurrentRootOwner {
    /// Seeds births from the roots reopen loaded, oldest first.
    pub(in crate::physical_runtime) fn seed_artifact_births<'root>(
        &self,
        roots: impl IntoIterator<Item = &'root DurablePhysicalRootManifest>,
    ) {
        let mut state = self.lock_publication_state();
        for root in roots {
            state.artifact_births.note_root(root);
        }
        let current = state.current_root.clone();
        state.artifact_births.note_root(&current);
    }

    /// Records that the publication on top of `source_root` places extent
    /// generation `(extent, generation)`; a publication that never lands
    /// leaves an entry no displacement ever asks for.
    pub(in crate::physical_runtime) fn note_extent_birth(
        &self,
        extent: u64,
        generation: u64,
        source_root: u64,
    ) {
        let mut state = self.lock_publication_state();
        insert_first(
            &mut state.artifact_births.extents,
            (extent, generation),
            source_root.saturating_add(1),
        );
    }

    /// Whether a durable pin is known to hold a root from `artifact`'s birth
    /// through the current root: draining it then only doubles its bytes,
    /// since the drained original stays until that pin expires.
    pub(in crate::physical_runtime) fn pinned_since_birth(
        &self,
        artifact: RetiredArtifact,
    ) -> bool {
        let (born, current) = {
            let state = self.lock_publication_state();
            (
                state.artifact_births.born(artifact),
                state.current_root.generation(),
            )
        };
        self.read_protection.pins().known_pin_between(born, current)
    }
}
