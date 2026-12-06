//! Reusable encoding space under the physical WAL writer's reservation lock.
mod claims;

use self::claims::{contains, AnchorClaimKey};
use std::collections::BTreeSet;

use worth_store_physical_format::wal_frame::WalFrameV1Assembly;
use worth_store_physical_format::{RecordAnchorName, MAXIMUM_BATCH_RECORD_ANCHOR_ADVANCES};

const INITIAL_CAPACITY: usize = 64 * 1024;
const RETAIN_CEILING: usize = 256 * 1024;

pub struct WalFrameScratch {
    payload: Vec<u8>,
    anchors: [AnchorClaimKey; MAXIMUM_BATCH_RECORD_ANCHOR_ADVANCES],
}

impl Default for WalFrameScratch {
    fn default() -> Self {
        Self {
            payload: Vec::with_capacity(INITIAL_CAPACITY),
            anchors: [AnchorClaimKey { first: 0, last: 0 }; MAXIMUM_BATCH_RECORD_ANCHOR_ADVANCES],
        }
    }
}

impl WalFrameScratch {
    pub fn group(&mut self) -> WalGroupScratch<'_> {
        WalGroupScratch {
            scratch: self,
            anchor_count: 0,
            overflow: BTreeSet::new(),
        }
    }
}

/// Anchor claims are local to one reservation attempt, including a replan
/// for a rotated segment. A wider physical group uses the ordered set.
pub struct WalGroupScratch<'a> {
    scratch: &'a mut WalFrameScratch,
    anchor_count: usize,
    overflow: BTreeSet<RecordAnchorName>,
}

impl WalGroupScratch<'_> {
    pub fn claim(&mut self, name: RecordAnchorName) -> bool {
        let [first, last] = name.padded_bytes().as_chunks::<16>().0 else {
            unreachable!("the canonical anchor name has two fixed halves");
        };
        let key = AnchorClaimKey {
            first: u128::from_le_bytes(*first),
            last: u128::from_le_bytes(*last),
        };
        if contains(&self.scratch.anchors[..self.anchor_count], key) {
            return false;
        }
        if self.anchor_count == MAXIMUM_BATCH_RECORD_ANCHOR_ADVANCES {
            return self.overflow.insert(name);
        }
        self.scratch.anchors[self.anchor_count] = key;
        self.anchor_count += 1;
        true
    }

    /// Lends the scratch as one member frame's assembly buffer; the frame
    /// is sealed and shared before the lease ends.
    pub fn encode_member<T>(&mut self, encode: impl FnOnce(WalFrameV1Assembly<'_>) -> T) -> T {
        let mut payload = WalMemberPayload(&mut self.scratch.payload);
        encode(WalFrameV1Assembly::begin(payload.bytes()))
    }
}

struct WalMemberPayload<'a>(&'a mut Vec<u8>);

impl WalMemberPayload<'_> {
    fn bytes(&mut self) -> &mut Vec<u8> {
        if self.0.capacity() == 0 {
            self.0.reserve_exact(INITIAL_CAPACITY);
        }
        self.0
    }
}

impl Drop for WalMemberPayload<'_> {
    fn drop(&mut self) {
        self.0.clear();
        if self.0.capacity() > RETAIN_CEILING {
            *self.0 = Vec::new();
        }
    }
}

#[cfg(test)]
mod tests;
