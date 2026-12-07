mod borrowed;
mod manifest_presence;
mod payload_projection;
#[path = "durable_root_routing/preallocated_encode.rs"]
mod preallocated_encode;
mod reference;

use crate::record_framing::decode_durable_frame;
use crate::{
    DurableFrameDenial, DurableFrameKind, PersistedRecordIdentity, PhysicalRecordFormatDeclaration,
};

use super::durable_root::RootManifestDenial;
use super::durable_root_entry::{decode_entry, encode_entry};
use super::durable_root_placement::CurrentPhysicalRecordPlacement;
use manifest_presence::BlobManifestPresence;
pub use reference::ManifestBlockReference;
pub(super) use reference::{decode_reference, encode_reference};

#[cfg(test)]
mod bounded_decode_tests;
mod decode_limits;

pub use borrowed::{PhysicalRootRoutingBlockView, RootRoutingBlockPreflight};
pub use decode_limits::{BoundedRootRoutingBlockDecodeDenial, RootRoutingBlockDecodeLimits};

const ROUTING_BLOCK_PREFIX_BYTES: usize = 40;
const ROUTING_REFERENCE_BYTES: usize = 72;
const ROUTING_LEAF_ENTRY_BYTES: usize = 88;

/// Sealed physical-coordinate scratch used by leaf uniqueness admission.
/// Its layout matches the compact coordinate retained by rooted observation.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct RootRoutingCoordinateKey((u8, u64, u64, u64));

impl RootRoutingCoordinateKey {
    fn from_placement(placement: CurrentPhysicalRecordPlacement) -> Self {
        Self(match placement {
            CurrentPhysicalRecordPlacement::Inline(value) => (
                1,
                value.segment().get(),
                value.page().get(),
                u64::from(value.slot().get()),
            ),
            CurrentPhysicalRecordPlacement::Extent(value) => (2, 0, value.extent().get(), 0),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhysicalRootRoutingBlock {
    Leaf {
        tree_identity: u64,
        generation: u64,
        block: u64,
        entries: Vec<CurrentPhysicalRecordPlacement>,
    },
    Branch {
        tree_identity: u64,
        generation: u64,
        block: u64,
        level: u16,
        children: Vec<ManifestBlockReference>,
    },
}

impl PhysicalRootRoutingBlock {
    pub fn owned_heap_bytes(&self) -> Option<u64> {
        match self {
            Self::Leaf { entries, .. } => u64::try_from(entries.capacity()).ok()?.checked_mul(
                u64::try_from(std::mem::size_of::<CurrentPhysicalRecordPlacement>()).ok()?,
            ),
            Self::Branch { children, .. } => u64::try_from(children.capacity())
                .ok()?
                .checked_mul(u64::try_from(std::mem::size_of::<ManifestBlockReference>()).ok()?),
        }
    }

    pub fn leaf(
        tree_identity: u64,
        generation: u64,
        block: u64,
        entries: Vec<CurrentPhysicalRecordPlacement>,
        capacity: u16,
    ) -> Option<Self> {
        if !leaf_identity_and_order(tree_identity, generation, block, &entries, capacity) {
            return None;
        }
        let mut scratch = Vec::<RootRoutingCoordinateKey>::with_capacity(entries.len());
        Self::leaf_with_uniqueness_scratch(
            tree_identity,
            generation,
            block,
            entries,
            capacity,
            &mut scratch,
        )
    }

    pub fn leaf_with_uniqueness_scratch(
        tree_identity: u64,
        generation: u64,
        block: u64,
        entries: Vec<CurrentPhysicalRecordPlacement>,
        capacity: u16,
        scratch: &mut Vec<RootRoutingCoordinateKey>,
    ) -> Option<Self> {
        (leaf_identity_and_order(tree_identity, generation, block, &entries, capacity)
            && placements_are_unique(&entries, scratch))
        .then_some(Self::Leaf {
            tree_identity,
            generation,
            block,
            entries,
        })
    }

    pub fn branch(
        tree_identity: u64,
        generation: u64,
        block: u64,
        level: u16,
        children: Vec<ManifestBlockReference>,
        capacity: u16,
    ) -> Option<Self> {
        (tree_identity != 0
            && generation != 0
            && block != 0
            && level != 0
            && !children.is_empty()
            && children.len() <= usize::from(capacity)
            && children.iter().all(|child| {
                child.level().checked_add(1) == Some(level) && child.generation() <= generation
            })
            && children
                .windows(2)
                .all(|pair| pair[0].last() < pair[1].first()))
        .then_some(Self::Branch {
            tree_identity,
            generation,
            block,
            level,
            children,
        })
    }

    pub const fn tree_identity(&self) -> u64 {
        match self {
            Self::Leaf { tree_identity, .. } | Self::Branch { tree_identity, .. } => *tree_identity,
        }
    }
    pub const fn block(&self) -> u64 {
        match self {
            Self::Leaf { block, .. } | Self::Branch { block, .. } => *block,
        }
    }
    pub const fn generation(&self) -> u64 {
        match self {
            Self::Leaf { generation, .. } | Self::Branch { generation, .. } => *generation,
        }
    }
    pub const fn level(&self) -> u16 {
        match self {
            Self::Leaf { .. } => 0,
            Self::Branch { level, .. } => *level,
        }
    }
    pub fn entries(&self) -> Option<&[CurrentPhysicalRecordPlacement]> {
        match self {
            Self::Leaf { entries, .. } => Some(entries),
            Self::Branch { .. } => None,
        }
    }
    pub fn children(&self) -> Option<&[ManifestBlockReference]> {
        match self {
            Self::Branch { children, .. } => Some(children),
            Self::Leaf { .. } => None,
        }
    }

    pub fn reference(&self, checksum: u32) -> ManifestBlockReference {
        let (first, last) = match self {
            Self::Leaf { entries, .. } => (
                entries.first().unwrap().record(),
                entries.last().unwrap().record(),
            ),
            Self::Branch { children, .. } => (
                children.first().unwrap().first(),
                children.last().unwrap().last(),
            ),
        };
        let reference = ManifestBlockReference::new(
            self.generation(),
            self.block(),
            self.level(),
            checksum,
            first,
            last,
        )
        .expect("a validated routing block has a valid reference");
        reference.with_blob_manifest_presence(match self {
            Self::Leaf { entries, .. } => BlobManifestPresence::leaf(entries.iter().copied()),
            Self::Branch { children, .. } => BlobManifestPresence::branch(children.iter().copied()),
        })
    }

    pub fn encode(&self, format: PhysicalRecordFormatDeclaration) -> Vec<u8> {
        let length = self
            .encoded_frame_bytes()
            .expect("admitted routing block length");
        self.encode_in_reserved(format, Vec::with_capacity(length))
            .expect("reserved routing block encoding")
    }

    pub fn decode(
        bytes: &[u8],
        capacity: u16,
    ) -> Result<(Self, PhysicalRecordFormatDeclaration), RootRoutingBlockDenial> {
        match Self::decode_bounded(
            bytes,
            capacity,
            RootRoutingBlockDecodeLimits {
                leaf_entries: u64::MAX,
                branch_children: u64::MAX,
            },
        ) {
            Ok(decoded) => Ok(decoded),
            Err(BoundedRootRoutingBlockDecodeDenial::Format(denial)) => Err(denial),
            Err(
                BoundedRootRoutingBlockDecodeDenial::LeafEntries { .. }
                | BoundedRootRoutingBlockDecodeDenial::BranchChildren { .. }
                | BoundedRootRoutingBlockDecodeDenial::CoordinateScratchInsufficient { .. },
            ) => {
                unreachable!("unbounded routing decode cannot exceed its cardinality")
            }
        }
    }

    pub fn decode_bounded(
        bytes: &[u8],
        capacity: u16,
        limits: RootRoutingBlockDecodeLimits,
    ) -> Result<(Self, PhysicalRecordFormatDeclaration), BoundedRootRoutingBlockDecodeDenial> {
        let (format, frame) = decode_durable_frame(bytes, DurableFrameKind::RootRoutingBlock)
            .map_err(RootRoutingBlockDenial::Frame)?;
        Self::project_payload(
            frame.payload,
            frame.identity,
            capacity,
            limits,
            frame.schema,
        )
        .map(|block| (block, format))
    }
}

fn leaf_identity_and_order(
    tree_identity: u64,
    generation: u64,
    block: u64,
    entries: &[CurrentPhysicalRecordPlacement],
    capacity: u16,
) -> bool {
    tree_identity != 0
        && generation != 0
        && block != 0
        && !entries.is_empty()
        && entries.len() <= usize::from(capacity)
        && entries
            .windows(2)
            .all(|pair| pair[0].record() < pair[1].record())
}

fn placements_are_unique(
    entries: &[CurrentPhysicalRecordPlacement],
    scratch: &mut Vec<RootRoutingCoordinateKey>,
) -> bool {
    if scratch.capacity() < entries.len() {
        return false;
    }
    scratch.clear();
    scratch.extend(
        entries
            .iter()
            .copied()
            .map(RootRoutingCoordinateKey::from_placement),
    );
    scratch.sort_unstable();
    let unique = scratch.windows(2).all(|pair| pair[0] != pair[1]);
    scratch.clear();
    unique
}

pub(super) fn encode_identity(target: &mut [u8], identity: PersistedRecordIdentity) {
    target[..16].copy_from_slice(&identity.allocation_epoch());
    target[16..24].copy_from_slice(&identity.ordinal().to_le_bytes());
}

pub(super) fn decode_identity(bytes: &[u8]) -> Option<PersistedRecordIdentity> {
    PersistedRecordIdentity::new(
        bytes[..16].try_into().ok()?,
        u64::from_le_bytes(bytes[16..24].try_into().ok()?),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootRoutingBlockDenial {
    Frame(DurableFrameDenial),
    MalformedPrefix,
    IdentityOrCapacity,
    LevelOrKind,
    MalformedLength,
    Placement(RootManifestDenial),
    InvalidReference,
    CanonicalOrder,
}
