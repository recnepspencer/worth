//! What a cache shard holds: raw page frames, and the charges of decoded
//! nodes.

use std::sync::Arc;

use worth_id::{usize_to_u64, HomeId};

use crate::cache::decoded::NodeOwner;
use crate::kernel::{GuardIdentity, GuardRange};
use crate::PageRef;

/// A page slot of one home.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct FrameKey {
    pub(crate) home: HomeId,
    pub(crate) slot: u64,
}

/// What a shard files an entry under: a slot's one raw frame, or the node
/// one decoded cache keeps for one generation of the slot.
#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum EntryKey {
    Frame(FrameKey),
    Node {
        page: FrameKey,
        cache: u64,
        generation: u64,
    },
}

pub(super) enum Entry {
    Frame(Frame),
    Node(NodeCharge),
}

/// A decoded node's charge. The node itself stays in its typed cache, which
/// `owner` asks to give it up.
pub(super) struct NodeCharge {
    pub(super) home: HomeId,
    pub(super) cache: u64,
    pub(super) page: PageRef,
    pub(super) bytes: u64,
    pub(super) owner: NodeOwner,
}

impl NodeCharge {
    pub(super) fn key(&self) -> EntryKey {
        node_key(self.home, self.cache, self.page)
    }
}

pub(super) fn node_key(home: HomeId, cache: u64, page: PageRef) -> EntryKey {
    EntryKey::Node {
        page: FrameKey {
            home,
            slot: page.slot(),
        },
        cache,
        generation: page.generation(),
    }
}

impl Entry {
    pub(super) fn key(&self) -> EntryKey {
        match self {
            Self::Frame(frame) => EntryKey::Frame(frame.key),
            Self::Node(node) => node.key(),
        }
    }

    pub(super) fn frame(&self) -> Option<&Frame> {
        match self {
            Self::Frame(frame) => Some(frame),
            Self::Node(_) => None,
        }
    }
}

pub(super) struct Frame {
    pub(super) key: FrameKey,
    pub(super) generation: u64,
    pub(super) bytes: Arc<[u8]>,
    pub(super) dirty: bool,
    pub(super) pins: u32,
}

impl Frame {
    pub(super) fn identity(&self) -> GuardIdentity {
        identity(self.key.slot, self.generation)
    }

    pub(super) fn held(&self) -> bool {
        self.dirty || self.pins > 0
    }

    pub(super) fn size(&self) -> u64 {
        usize_to_u64(self.bytes.len())
    }

    /// The bytes this frame charges to the pinned budget: its size while
    /// any pin holds it.
    pub(super) fn pinned_size(&self) -> u64 {
        if self.pins > 0 {
            self.size()
        } else {
            0
        }
    }
}

/// A frame to admit.
pub(crate) struct NewFrame {
    pub(crate) key: FrameKey,
    pub(crate) generation: u64,
    pub(crate) bytes: Arc<[u8]>,
    pub(crate) dirty: bool,
}

/// The identity a frame is filled and looked up under: one page slot at one
/// generation.
pub(crate) fn identity(slot: u64, generation: u64) -> GuardIdentity {
    GuardIdentity {
        range: GuardRange {
            arena: 0,
            offset: slot,
            length: 1,
        },
        generation,
    }
}
