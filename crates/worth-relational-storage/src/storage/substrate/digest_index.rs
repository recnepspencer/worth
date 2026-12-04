//! Rebuildable canonical Patricia commitment. Shape depends only on keys, never
//! insertion order, allocation identity, balancing history, or retained roots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DigestIndexError {
    OpaqueBranch,
    NonCanonicalKeys,
    Request(crate::execution::denial_cause::RelationalExecutionDenialCause),
}
use crate::storage::substrate::{StorageAllocation as Arc, StorageAllocationVisitor};
use sha2::{Digest, Sha256};
use std::sync::OnceLock;

pub mod aligned;
pub mod append_frontier;
pub mod carrier;
pub mod construction;
mod edit;
use construction::{build_sorted, poll};
#[cfg(test)]
mod carrier_tests;
#[cfg(test)]
mod funding_tests;
#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Default)]
pub struct DigestIndex {
    root: Option<Arc<Node>>,
    history_last_value: Option<Arc<HistoryLastValue>>,
}

#[derive(Debug, Clone)]
struct HistoryLastValue {
    key: u128,
    value: [u8; 32],
}

#[derive(Debug)]
struct Node {
    key: u128,
    bit: u32,
    digest: OnceLock<[u8; 32]>,
    children: Option<[Arc<Node>; 2]>,
    nodes: usize,
    _memory: Option<worth_execution::ExecutionMemoryReservation>,
}

impl Clone for Node {
    fn clone(&self) -> Self {
        // Existing ordinary path copying remains explicitly unqualified. The
        // controlled cold builder admits every actual new node independently.
        Self {
            key: self.key,
            bit: self.bit,
            digest: self.digest.clone(),
            children: self.children.clone(),
            nodes: self.nodes,
            _memory: None,
        }
    }
}

impl DigestIndex {
    /// Rebuild at an explicit trust boundary. Cost: entries plus tree nodes.
    pub fn cold(
        lane: &super::maintenance::ReconstructionLane<'_>,
        entries: &[(u128, [u8; 32])],
    ) -> Result<Self, DigestIndexError> {
        if !entries.windows(2).all(|pair| pair[0].0 < pair[1].0) {
            return Err(DigestIndexError::NonCanonicalKeys);
        }
        Ok(Self::from_sorted_entries(lane, entries))
    }

    pub fn is_empty(&self) -> bool {
        self.root.is_none()
    }

    /// An opaque historical sibling cannot answer absence inside its range.
    pub fn contains_key(&self, key: u128) -> Result<bool, DigestIndexError> {
        let mut node = self.root.as_deref();
        while let Some(current) = node {
            if (current.key ^ key).leading_zeros() < current.bit {
                return Ok(false);
            }
            if current.bit == 128 {
                return Ok(true);
            }
            let children = current
                .children
                .as_ref()
                .ok_or(DigestIndexError::OpaqueBranch)?;
            node = Some(&children[direction(key, current.bit)]);
        }
        Ok(false)
    }

    pub fn digest(&self) -> [u8; 32] {
        self.root
            .as_ref()
            .map_or_else(empty_digest, |root| root.digest())
    }

    pub fn set(&mut self, key: u128, value: Option<[u8; 32]>) -> Result<(), DigestIndexError> {
        edit::apply(&mut self.root, key, value, None)?;
        if self
            .history_last_value
            .as_ref()
            .is_some_and(|last| key >= last.key)
        {
            self.history_last_value = value.map(|value| Arc::new(HistoryLastValue { key, value }));
        }
        Ok(())
    }

    /// Path-copy a current authenticated index under the request paying for new nodes.
    pub fn set_for_request(
        &mut self,
        key: u128,
        value: Option<[u8; 32]>,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), DigestIndexError> {
        if self.history_last_value.is_some() {
            return Err(DigestIndexError::OpaqueBranch);
        }
        edit::apply(&mut self.root, key, value, Some(request))
    }

    pub fn allocation_bytes(&self) -> u64 {
        self.root
            .as_ref()
            .map_or(0, |root| root.nodes as u64 * Arc::<Node>::layout_bytes())
            + self
                .history_last_value
                .as_ref()
                .map_or(0, |_| Arc::<HistoryLastValue>::layout_bytes())
    }
}

impl Node {
    /// Immutable children are the equivalence basis. Edits invalidate only the
    /// copied path; publishing a batch hashes its dirty closure once, even
    /// when many changed keys share ancestors. Opaque siblings carry a digest.
    fn digest(&self) -> [u8; 32] {
        *self.digest.get_or_init(|| {
            branch_digest(
                self.bit,
                self.children.as_ref().expect("only branches defer hashing"),
            )
        })
    }
    fn branch(bit: u32, children: [Arc<Node>; 2]) -> Self {
        Self {
            key: children[0].key,
            bit,
            digest: OnceLock::new(),
            nodes: 1 + children[0].nodes + children[1].nodes,
            children: Some(children),
            _memory: None,
        }
    }
}
fn branch_digest(bit: u32, children: &[Arc<Node>; 2]) -> [u8; 32] {
    hash(
        2,
        &[
            &bit.to_be_bytes(),
            &children[0].digest(),
            &children[1].digest(),
        ],
    )
}

fn direction(key: u128, bit: u32) -> usize {
    ((key >> (127 - bit)) & 1) as usize
}

fn hash(tag: u8, chunks: &[&[u8]]) -> [u8; 32] {
    crate::execution::phase_observation::hash_bytes(
        crate::execution::phase_observation::HashPurpose::ContentIndex,
        b"worth.relational.content-index.v1\0".len()
            + 1
            + chunks.iter().map(|chunk| chunk.len()).sum::<usize>(),
    );
    let mut hash = Sha256::new();
    hash.update(b"worth.relational.content-index.v1\0");
    hash.update([tag]);
    for chunk in chunks {
        hash.update(chunk);
    }
    hash.finalize().into()
}

fn empty_digest() -> [u8; 32] {
    static EMPTY: OnceLock<[u8; 32]> = OnceLock::new();
    *EMPTY.get_or_init(|| hash(0, &[]))
}

/// Operations used by the Relational owners.
pub trait DigestIndexOwnerPort: Sized {
    /// Cold reconstruction of the same key-shaped Patricia commitment without
    /// copying an immutable path for every successive insertion.
    fn from_sorted_entries(
        lane: &super::maintenance::ReconstructionLane<'_>,
        entries: &[(u128, [u8; 32])],
    ) -> Self;
    fn from_sorted_entries_for_request(
        lane: &super::maintenance::ReconstructionLane<'_>,
        entries: &[(u128, [u8; 32])],
        request: Option<&worth_execution::ExecutionRequest<'_, '_>>,
    ) -> Result<Self, DigestIndexError>;
    fn construction_quote(entries: usize) -> Option<(u64, u64)>;
    /// Existing paths plus at most a split and new leaf coexist with the predecessor.
    fn edit_quote(&self, key: u128) -> (u64, u64);
    fn visit_allocations(&self, visitor: &mut dyn StorageAllocationVisitor);
}

impl DigestIndexOwnerPort for DigestIndex {
    fn from_sorted_entries(
        lane: &super::maintenance::ReconstructionLane<'_>,
        entries: &[(u128, [u8; 32])],
    ) -> Self {
        debug_assert!(
            /* Proof: from_sorted_entries is private to commitment rebuilds: its callers sort the unique arena slot or adjacency slot keys before construction. Partial media frontiers use from_append_frontier validation instead. */
            entries.windows(2).all(|pair| pair[0].0 < pair[1].0)
        );
        Self {
            root: (!entries.is_empty()).then(|| {
                build_sorted(lane, entries, None)
                    .expect("ordinary sorted construction has no request refusal")
            }),
            history_last_value: None,
        }
    }

    fn from_sorted_entries_for_request(
        lane: &super::maintenance::ReconstructionLane<'_>,
        entries: &[(u128, [u8; 32])],
        request: Option<&worth_execution::ExecutionRequest<'_, '_>>,
    ) -> Result<Self, DigestIndexError> {
        for pair in entries.windows(2) {
            poll(request)?;
            if pair[0].0 >= pair[1].0 {
                return Err(DigestIndexError::NonCanonicalKeys);
            }
        }
        Ok(Self {
            root: if entries.is_empty() {
                None
            } else {
                Some(build_sorted(lane, entries, request)?)
            },
            history_last_value: None,
        })
    }

    fn construction_quote(entries: usize) -> Option<(u64, u64)> {
        let nodes = if entries == 0 {
            0
        } else {
            entries.checked_mul(2)?.checked_sub(1)?
        };
        Some((
            nodes as u64,
            (nodes as u64).checked_mul(Arc::<Node>::layout_bytes())?,
        ))
    }

    fn edit_quote(&self, key: u128) -> (u64, u64) {
        let mut nodes = 2_u64;
        let mut current = self.root.as_deref();
        while let Some(node) = current {
            nodes += 1;
            if (node.key ^ key).leading_zeros() < node.bit || node.bit == 128 {
                break;
            }
            current = node
                .children
                .as_ref()
                .map(|children| &*children[direction(key, node.bit)]);
        }
        (nodes * 128, nodes * Arc::<Node>::layout_bytes())
    }

    fn visit_allocations(&self, visitor: &mut dyn StorageAllocationVisitor) {
        if let Some(last) = &self.history_last_value {
            visitor.visit(last.observation(false));
        }
        fn walk(node: &Arc<Node>, visitor: &mut dyn StorageAllocationVisitor) {
            if visitor.visit(node.observation(false))
                && let Some(children) = &node.children
            {
                for child in children {
                    walk(child, visitor);
                }
            }
        }
        if let Some(root) = &self.root {
            walk(root, visitor);
        }
    }
}
