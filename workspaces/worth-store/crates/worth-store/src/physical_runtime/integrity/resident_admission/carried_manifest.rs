//! The routing, segment-membership and free-space membership blocks a
//! WAL-first commit staged, carried into the next commit's reads of them as
//! their admission.
//!
//! Every commit rewrites the root and tail leaf of these trees, and staged
//! frames carry no resident validation memo, so the next commit validated each
//! one fresh: two frame CRC32C passes, the whole-frame checksum its parent
//! reference names, and a decode. Yet the resident frame is byte-exact to the
//! bytes the format encoder produced in this incarnation (staging proved the
//! retained copy against them). A carried block admits a resident frame only
//! for a live serving incarnation, only when every resident byte equals the
//! carried bytes, and only when the scope predicate fresh validation applies
//! holds: the whole-frame checksum equals the reader's reference checksum, and
//! the decoded block's tree identity and reference (generation, block, level,
//! first and last key) are the reader's. The carried bytes are the encoder's
//! sealed output, so their whole-frame checksum follows from the stored frame
//! checksum in the 48 header bytes (`sealed_frame_artifact_checksum`) without
//! a pass over the payload; a frame failing its own check gets a different
//! checksum and is refused as fresh validation refuses it. The decode runs
//! once per carried block; later reads of the same reference in the commit
//! reuse the decoded block. Anything else, including a cold reload that
//! differs in any byte, takes ordinary fresh admission unchanged
//! (`specs/lean/carried_manifest_admission`).

use std::sync::{Arc, Mutex, PoisonError};

use worth_store_physical_format::{
    sealed_frame_artifact_checksum, FreeSpaceBlockReference, FreeSpaceMembershipBlockDecodeLimits,
    ManifestBlockReference, PhysicalFreeSpaceMembershipBlock, PhysicalRootRoutingBlock,
    PhysicalSegmentMembershipBlock, RecordArtifactFile, RootRoutingBlockDecodeLimits,
    SegmentManifestBlockReference, SegmentMembershipBlockDecodeLimits, DURABLE_FRAME_HEADER_BYTES,
};

use super::load::ResidentAdmissionContext;

/// Most staged manifest bytes one commit carries. A commit staging more (a
/// bulk append rewriting many leaves) carries nothing, so the next commit
/// admits those blocks fresh; the retained copy never exceeds this bound.
pub(in crate::physical_runtime) const MAX_CARRIED_MANIFEST_BYTES: usize = 64 * 1024;

pub(in crate::physical_runtime) struct CarriedManifestFrames {
    frames: Vec<CarriedManifestFrame>,
}

struct CarriedManifestFrame {
    artifact: RecordArtifactFile,
    bytes: Vec<u8>,
    admitted: Mutex<Option<AdmittedCarriedBlock>>,
}

/// The decoded block of a carried frame and the scope it was admitted under.
enum AdmittedCarriedBlock {
    Routing(Admitted<RoutingBlocks>),
    Membership(Admitted<MembershipBlocks>),
    FreeSpace(Admitted<FreeSpaceBlocks>),
}

struct Admitted<Family: CarriedBlockFamily> {
    tree: u64,
    reference: Family::Reference,
    capacity: u16,
    block: Arc<Family::Block>,
}

impl CarriedManifestFrames {
    /// The routing and membership frames among a commit's staged
    /// manifest frames, each the exact bytes staging retained. `None` when
    /// there are none or they exceed [`MAX_CARRIED_MANIFEST_BYTES`].
    pub(in crate::physical_runtime) fn from_staged(
        staged: Vec<(RecordArtifactFile, Vec<u8>)>,
    ) -> Option<Self> {
        let mut total = 0_usize;
        let mut frames = Vec::new();
        for (artifact, bytes) in staged {
            if !matches!(
                artifact,
                RecordArtifactFile::RootRoutingBlock { .. }
                    | RecordArtifactFile::SegmentMembershipBlock { .. }
                    | RecordArtifactFile::FreeSpaceMembershipBlock { .. }
            ) {
                continue;
            }
            total = total.checked_add(bytes.len())?;
            if total > MAX_CARRIED_MANIFEST_BYTES {
                return None;
            }
            frames.push(CarriedManifestFrame {
                artifact,
                bytes,
                admitted: Mutex::new(None),
            });
        }
        (!frames.is_empty()).then_some(Self { frames })
    }

    /// The routing block `reference` names under tree `tree`, when `resident`
    /// is exactly its carried frame; `None` sends the reader to fresh
    /// admission. Every read of the same scope shares the one decoded block.
    pub(in crate::physical_runtime) fn admit_routing_block(
        &self,
        context: &ResidentAdmissionContext<'_>,
        resident: &[u8],
        tree: u64,
        reference: ManifestBlockReference,
        capacity: u16,
    ) -> Option<Arc<PhysicalRootRoutingBlock>> {
        self.admit::<RoutingBlocks>(context, resident, tree, reference, capacity)
    }

    /// The segment-membership block `reference` names, as for routing blocks.
    pub(in crate::physical_runtime) fn admit_membership_block(
        &self,
        context: &ResidentAdmissionContext<'_>,
        resident: &[u8],
        tree: u64,
        reference: SegmentManifestBlockReference,
        capacity: u16,
    ) -> Option<PhysicalSegmentMembershipBlock> {
        self.admit::<MembershipBlocks>(context, resident, tree, reference, capacity)
            .map(Arc::unwrap_or_clone)
    }

    /// The free-space membership block `reference` names, as for routing
    /// blocks.
    pub(in crate::physical_runtime) fn admit_free_space_block(
        &self,
        context: &ResidentAdmissionContext<'_>,
        resident: &[u8],
        tree: u64,
        reference: FreeSpaceBlockReference,
        capacity: u16,
    ) -> Option<PhysicalFreeSpaceMembershipBlock> {
        self.admit::<FreeSpaceBlocks>(context, resident, tree, reference, capacity)
            .map(Arc::unwrap_or_clone)
    }

    fn admit<Family: CarriedBlockFamily>(
        &self,
        context: &ResidentAdmissionContext<'_>,
        resident: &[u8],
        tree: u64,
        reference: Family::Reference,
        capacity: u16,
    ) -> Option<Arc<Family::Block>> {
        let artifact = Family::artifact(reference);
        let frame = self
            .frames
            .iter()
            .find(|frame| frame.artifact == artifact)?;
        if frame.bytes != resident {
            return None;
        }
        context.require_live().ok()?;
        let mut admitted = frame
            .admitted
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(held) = admitted.as_ref().and_then(Family::held)
            && held.tree == tree
            && held.reference == reference
            && held.capacity == capacity
        {
            return Some(Arc::clone(&held.block));
        }
        let block = Family::project(&frame.bytes, reference, capacity)?;
        let checksum = sealed_frame_artifact_checksum(&frame.bytes)?;
        if !Family::binds(&block, tree, reference, checksum) {
            return None;
        }
        let block = Arc::new(block);
        *admitted = Some(Family::hold(Admitted {
            tree,
            reference,
            capacity,
            block: Arc::clone(&block),
        }));
        Some(block)
    }
}

/// One manifest block family's carried admission: its artifact name, the
/// payload projection a memo-reusing read runs, and the scope binding fresh
/// validation checks after its frame checksums.
trait CarriedBlockFamily: Sized {
    type Reference: Copy + Eq;
    type Block: Clone;

    fn artifact(reference: Self::Reference) -> RecordArtifactFile;
    fn project(frame: &[u8], reference: Self::Reference, capacity: u16) -> Option<Self::Block>;
    fn binds(block: &Self::Block, tree: u64, reference: Self::Reference, checksum: u32) -> bool;
    fn held(admitted: &AdmittedCarriedBlock) -> Option<&Admitted<Self>>;
    fn hold(admitted: Admitted<Self>) -> AdmittedCarriedBlock;
}

struct RoutingBlocks;
struct MembershipBlocks;
struct FreeSpaceBlocks;

impl CarriedBlockFamily for RoutingBlocks {
    type Reference = ManifestBlockReference;
    type Block = PhysicalRootRoutingBlock;

    fn artifact(reference: ManifestBlockReference) -> RecordArtifactFile {
        RecordArtifactFile::RootRoutingBlock {
            generation: reference.generation(),
            block: reference.block(),
        }
    }

    fn project(
        frame: &[u8],
        reference: ManifestBlockReference,
        capacity: u16,
    ) -> Option<PhysicalRootRoutingBlock> {
        let schema = *frame.get(9)?;
        PhysicalRootRoutingBlock::project_payload(
            frame.get(DURABLE_FRAME_HEADER_BYTES..)?,
            reference.block(),
            capacity,
            RootRoutingBlockDecodeLimits {
                leaf_entries: u64::from(capacity),
                branch_children: u64::from(capacity),
            },
            schema,
        )
        .ok()
    }

    fn binds(
        block: &PhysicalRootRoutingBlock,
        tree: u64,
        reference: ManifestBlockReference,
        checksum: u32,
    ) -> bool {
        checksum == reference.checksum()
            && block.tree_identity() == tree
            && block.reference(checksum) == reference
    }

    fn held(admitted: &AdmittedCarriedBlock) -> Option<&Admitted<Self>> {
        match admitted {
            AdmittedCarriedBlock::Routing(held) => Some(held),
            AdmittedCarriedBlock::Membership(_) | AdmittedCarriedBlock::FreeSpace(_) => None,
        }
    }

    fn hold(admitted: Admitted<Self>) -> AdmittedCarriedBlock {
        AdmittedCarriedBlock::Routing(admitted)
    }
}

impl CarriedBlockFamily for MembershipBlocks {
    type Reference = SegmentManifestBlockReference;
    type Block = PhysicalSegmentMembershipBlock;

    fn artifact(reference: SegmentManifestBlockReference) -> RecordArtifactFile {
        RecordArtifactFile::SegmentMembershipBlock {
            generation: reference.generation(),
            block: reference.block(),
        }
    }

    fn project(
        frame: &[u8],
        reference: SegmentManifestBlockReference,
        capacity: u16,
    ) -> Option<PhysicalSegmentMembershipBlock> {
        PhysicalSegmentMembershipBlock::project_payload(
            frame.get(DURABLE_FRAME_HEADER_BYTES..)?,
            reference.block(),
            capacity,
            SegmentMembershipBlockDecodeLimits {
                leaf_entries: u64::from(capacity),
                branch_children: u64::from(capacity),
            },
        )
        .ok()
    }

    fn binds(
        block: &PhysicalSegmentMembershipBlock,
        tree: u64,
        reference: SegmentManifestBlockReference,
        checksum: u32,
    ) -> bool {
        checksum == reference.checksum()
            && block.tree_identity() == tree
            && block.reference(checksum) == reference
    }

    fn held(admitted: &AdmittedCarriedBlock) -> Option<&Admitted<Self>> {
        match admitted {
            AdmittedCarriedBlock::Membership(held) => Some(held),
            AdmittedCarriedBlock::Routing(_) | AdmittedCarriedBlock::FreeSpace(_) => None,
        }
    }

    fn hold(admitted: Admitted<Self>) -> AdmittedCarriedBlock {
        AdmittedCarriedBlock::Membership(admitted)
    }
}

impl CarriedBlockFamily for FreeSpaceBlocks {
    type Reference = FreeSpaceBlockReference;
    type Block = PhysicalFreeSpaceMembershipBlock;

    fn artifact(reference: FreeSpaceBlockReference) -> RecordArtifactFile {
        RecordArtifactFile::FreeSpaceMembershipBlock {
            generation: reference.generation(),
            block: reference.block(),
        }
    }

    fn project(
        frame: &[u8],
        reference: FreeSpaceBlockReference,
        capacity: u16,
    ) -> Option<PhysicalFreeSpaceMembershipBlock> {
        PhysicalFreeSpaceMembershipBlock::project_payload(
            frame.get(DURABLE_FRAME_HEADER_BYTES..)?,
            reference.block(),
            capacity,
            FreeSpaceMembershipBlockDecodeLimits {
                leaf_entries: u64::from(capacity),
                branch_children: u64::from(capacity),
            },
        )
        .ok()
    }

    fn binds(
        block: &PhysicalFreeSpaceMembershipBlock,
        tree: u64,
        reference: FreeSpaceBlockReference,
        checksum: u32,
    ) -> bool {
        checksum == reference.checksum()
            && block.tree_identity() == tree
            && block.reference(checksum) == reference
    }

    fn held(admitted: &AdmittedCarriedBlock) -> Option<&Admitted<Self>> {
        match admitted {
            AdmittedCarriedBlock::FreeSpace(held) => Some(held),
            AdmittedCarriedBlock::Routing(_) | AdmittedCarriedBlock::Membership(_) => None,
        }
    }

    fn hold(admitted: Admitted<Self>) -> AdmittedCarriedBlock {
        AdmittedCarriedBlock::FreeSpace(admitted)
    }
}
