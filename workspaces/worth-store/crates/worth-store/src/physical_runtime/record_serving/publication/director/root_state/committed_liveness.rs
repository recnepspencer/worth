//! Which staged artifacts of a collapsed committed chain the published root
//! still reaches.
//!
//! Every WAL-first commit stages its own successor root: a root manifest, a
//! free-space manifest, a copy of each manifest-tree path it changed and the
//! tail segment generation it appended to. Once a later commit of the chain
//! copies that path or tail again, the earlier copy is read only by the
//! intermediate committed roots, which no checkpoint publishes (except a
//! durably pinned one, which checkpoint writes too). The walk starts at every
//! written root and descends only through blocks the chain staged: an
//! artifact already on media predates the chain and cannot name a staged one.
//!
//! Only an artifact the chain created can be omitted. A frame of an artifact
//! already on media, an extent arena frame and any kind the walk does not
//! interpret are always written; a staged block that does not decode keeps
//! every frame.

use std::collections::{BTreeMap, BTreeSet};

use worth_store_physical_format::{
    DurablePhysicalRootManifest, FreeSpaceBlockReference, ManifestBlockReference,
    PhysicalFreeSpaceMembershipBlock, PhysicalRootRoutingBlock, PhysicalSegmentMembershipBlock,
    RecordArtifactFile, ReleaseCustodyHeadBlockReferenceV1, ReleaseCustodyHeadBlockV1,
    SegmentManifestBlockReference,
};

use crate::physical_runtime::record_serving::StagedCandidateFrame;

/// The staged artifacts the written roots reach, and those the chain created.
pub(in super::super) struct CommittedChainLiveness {
    generations: BTreeSet<u64>,
    created: BTreeSet<RecordArtifactFile>,
    reached: BTreeSet<RecordArtifactFile>,
}

impl CommittedChainLiveness {
    /// `roots` are the roots checkpoint writes: the published root and every
    /// durably pinned intermediate root. `None` when a staged block does not
    /// decode: then every frame is kept.
    pub(in super::super) fn of<'frame>(
        roots: &[DurablePhysicalRootManifest],
        frames: impl IntoIterator<Item = &'frame StagedCandidateFrame>,
    ) -> Option<Self> {
        let mut blocks = BTreeMap::new();
        let mut created = BTreeSet::new();
        for frame in frames {
            let artifact = frame.artifact();
            if frame.coordinate().offset() == 0
                && !matches!(artifact, RecordArtifactFile::ExtentArena { .. })
            {
                created.insert(artifact);
                blocks.insert(artifact, frame.bytes());
            }
        }
        let mut walk = Walk {
            blocks,
            reached: BTreeSet::new(),
        };
        for root in roots {
            walk.root(root)?;
        }
        Some(Self {
            generations: roots
                .iter()
                .map(DurablePhysicalRootManifest::generation)
                .collect(),
            created,
            reached: walk.reached,
        })
    }

    /// Whether checkpoint writes the frames of `artifact`.
    pub(in super::super) fn keeps(&self, artifact: RecordArtifactFile) -> bool {
        if !self.created.contains(&artifact) {
            return true;
        }
        match artifact {
            RecordArtifactFile::RootManifest { generation }
            | RecordArtifactFile::FreeSpaceManifest { generation } => {
                self.generations.contains(&generation)
            }
            RecordArtifactFile::RootRoutingBlock { .. }
            | RecordArtifactFile::SegmentMembershipBlock { .. }
            | RecordArtifactFile::FreeSpaceMembershipBlock { .. }
            | RecordArtifactFile::ReleaseCustodyHeadBlock { .. }
            | RecordArtifactFile::Segment { .. } => self.reached.contains(&artifact),
            RecordArtifactFile::BootstrapCatalog
            | RecordArtifactFile::CurrentRootSelector
            | RecordArtifactFile::PreviousRootSelector
            | RecordArtifactFile::RootSelectorCandidate { .. }
            | RecordArtifactFile::CatalogCandidate { .. }
            | RecordArtifactFile::SegmentManifest { .. }
            | RecordArtifactFile::ExtentArena { .. } => true,
        }
    }

    /// Whether the source tail can have a file to retire after writeback.
    pub(super) fn keeps_inline_tail(&self, source: &DurablePhysicalRootManifest) -> bool {
        source.last_inline_segment().is_none_or(|tail| {
            self.keeps(RecordArtifactFile::Segment {
                segment: tail.segment_id().get(),
                generation: tail.generation().get(),
            })
        })
    }
}

struct Walk<'frame> {
    blocks: BTreeMap<RecordArtifactFile, &'frame [u8]>,
    reached: BTreeSet<RecordArtifactFile>,
}

impl<'frame> Walk<'frame> {
    fn root(&mut self, root: &DurablePhysicalRootManifest) -> Option<()> {
        if let Some(reference) = root.routing_root() {
            self.routing(reference)?;
        }
        if let Some(reference) = root.segment_root() {
            self.segments(reference)?;
        }
        if let Some(reference) = root.free_space_root() {
            self.free_space(reference)?;
        }
        if let Some(reference) = root.release_custody_head_root() {
            self.release_heads(reference, root.tree_identity())?;
        }
        if let Some(tail) = root.last_inline_segment() {
            self.reached.insert(RecordArtifactFile::Segment {
                segment: tail.segment_id().get(),
                generation: tail.generation().get(),
            });
        }
        Some(())
    }

    /// The staged bytes of `artifact`, marking it reached; `None` when it is
    /// already on media.
    fn staged(&mut self, artifact: RecordArtifactFile) -> Option<&'frame [u8]> {
        let bytes = self.blocks.get(&artifact).copied()?;
        self.reached.insert(artifact);
        Some(bytes)
    }

    fn routing(&mut self, reference: ManifestBlockReference) -> Option<()> {
        let Some(bytes) = self.staged(RecordArtifactFile::RootRoutingBlock {
            generation: reference.generation(),
            block: reference.block(),
        }) else {
            return Some(());
        };
        let (block, _) = PhysicalRootRoutingBlock::decode(bytes, u16::MAX).ok()?;
        for child in block.children().unwrap_or_default() {
            self.routing(*child)?;
        }
        Some(())
    }

    fn segments(&mut self, reference: SegmentManifestBlockReference) -> Option<()> {
        let Some(bytes) = self.staged(RecordArtifactFile::SegmentMembershipBlock {
            generation: reference.generation(),
            block: reference.block(),
        }) else {
            return Some(());
        };
        let (block, _) = PhysicalSegmentMembershipBlock::decode(bytes, u16::MAX).ok()?;
        for child in block.children().unwrap_or_default() {
            self.segments(*child)?;
        }
        for entry in block.entries().unwrap_or_default() {
            self.reached.insert(RecordArtifactFile::Segment {
                segment: entry.page_cell().segment_id().get(),
                generation: entry.data_generation(),
            });
        }
        Some(())
    }

    fn free_space(&mut self, reference: FreeSpaceBlockReference) -> Option<()> {
        let Some(bytes) = self.staged(RecordArtifactFile::FreeSpaceMembershipBlock {
            generation: reference.generation(),
            block: reference.block(),
        }) else {
            return Some(());
        };
        let (block, _) = PhysicalFreeSpaceMembershipBlock::decode(bytes, u16::MAX).ok()?;
        for child in block.children().unwrap_or_default() {
            self.free_space(*child)?;
        }
        Some(())
    }

    fn release_heads(
        &mut self,
        reference: ReleaseCustodyHeadBlockReferenceV1,
        tree: u64,
    ) -> Option<()> {
        let Some(bytes) = self.staged(RecordArtifactFile::ReleaseCustodyHeadBlock {
            generation: reference.generation(),
            block: reference.block(),
        }) else {
            return Some(());
        };
        let (block, _) = ReleaseCustodyHeadBlockV1::decode(bytes, reference, tree).ok()?;
        for child in block.children().unwrap_or_default() {
            self.release_heads(*child, tree)?;
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::CommittedChainLiveness;
    use worth_store_physical_format::RecordArtifactFile;

    #[test]
    fn collapse_writes_retained_manifests_and_keeps_already_published_frames() {
        let prior = RecordArtifactFile::RootManifest { generation: 1 };
        let intermediate = RecordArtifactFile::RootManifest { generation: 2 };
        let retained = RecordArtifactFile::RootManifest { generation: 3 };
        let liveness = CommittedChainLiveness {
            generations: [3].into(),
            created: [intermediate, retained].into(),
            reached: Default::default(),
        };

        assert!(liveness.keeps(prior));
        assert!(!liveness.keeps(intermediate));
        assert!(liveness.keeps(retained));
    }
}
