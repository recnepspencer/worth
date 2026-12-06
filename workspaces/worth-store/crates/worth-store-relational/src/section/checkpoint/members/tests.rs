//! Checkpoint member transport: what it bills and what it publishes.
use super::*;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use worth_execution::{
    CancellationSource, ExecutionRequestArrayBuilder, SerialMemoryBudget, SerialRequest,
};

mod bill;
mod publication;
mod staged;

const MIB: usize = 1 << 20;

fn serial(limit: Option<u64>) -> (SerialRequest, SerialMemoryBudget) {
    let budget = SerialMemoryBudget::new(limit);
    let serial =
        SerialRequest::from_memory(budget.clone(), CancellationSource::new().token(), None);
    (serial, budget)
}

/// Deterministic, member-distinct content of `length` bytes.
fn content(seed: u8, length: usize) -> impl Iterator<Item = u8> {
    (0..length).map(move |at| seed.wrapping_mul(31).wrapping_add((at % 251) as u8))
}

/// A new checkpoint member whose bytes the checkpoint's request admitted,
/// sealed exactly as checkpoint capture seals its members.
fn funded(
    execution: ExecutionRequest<'_, '_>,
    seed: u8,
    length: usize,
) -> RelationalCheckpointMember {
    let mut builder = ExecutionRequestArrayBuilder::allocate(execution, length).unwrap();
    let mut source = content(seed, length);
    let mut chunk = Vec::with_capacity(64 << 10);
    loop {
        chunk.clear();
        chunk.extend(source.by_ref().take(64 << 10));
        if chunk.is_empty() {
            break;
        }
        builder.extend_from_slice(&chunk).unwrap();
    }
    let bytes = builder.seal_immutable_bytes().unwrap();
    assert!(
        bytes.charged_payload_bytes().is_some(),
        "the fixture models request-funded checkpoint bytes"
    );
    new_member(bytes)
}

/// A new checkpoint member over bytes no execution request admitted.
fn external(seed: u8, length: usize) -> RelationalCheckpointMember {
    let bytes = content(seed, length).collect::<Vec<_>>().into_boxed_slice();
    new_member(ExecutionImmutableBytes::from_external_bytes(Arc::new(
        bytes,
    )))
}

fn new_member(bytes: ExecutionImmutableBytes) -> RelationalCheckpointMember {
    RelationalCheckpointMember::New {
        locator: Key {
            sha256: Sha256::digest(bytes.bytes()).into(),
            length: bytes.len() as u64,
        },
        bytes,
    }
}

fn source_bytes(member: &RelationalCheckpointMember) -> &ExecutionImmutableBytes {
    let RelationalCheckpointMember::New { bytes, .. } = member else {
        panic!("fixture members are new");
    };
    bytes
}

/// The member table the transport retains for `count` members.
fn table(count: usize) -> u64 {
    std::alloc::Layout::array::<AnchoredRecordMember>(count)
        .unwrap()
        .size() as u64
}

fn transport_new(
    members: &[RelationalCheckpointMember],
    managed_index: Option<Key>,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<Transport, Denial> {
    let staged = StagedChunks::new();
    transport(
        members,
        managed_index,
        std::iter::empty(),
        (&[], &staged),
        execution,
    )
}

/// Every transported member shares its checkpoint member's allocation and
/// key; only the managed index member is isolated. Returns how many member
/// bytes the transport copied: always zero.
fn copied_bytes(
    members: &[RelationalCheckpointMember],
    managed_index: Option<Key>,
    transported: &[AnchoredRecordMember],
) -> usize {
    assert_eq!(transported.len(), members.len());
    let mut copied = 0;
    for member in transported {
        let (key, bytes, isolated) = match member {
            AnchoredRecordMember::Shared { key, bytes } => (key, bytes, false),
            AnchoredRecordMember::SharedIsolated { key, bytes } => (key, bytes, true),
            other => panic!("checkpoint members leave in shared custody, got {other:?}"),
        };
        let source = members
            .iter()
            .find(|candidate| candidate.locator().sha256 == *key)
            .expect("every transported member names a checkpoint member");
        assert_eq!(isolated, managed_index == Some(source.locator()));
        assert_eq!(bytes.bytes(), source_bytes(source).bytes());
        if !std::ptr::eq(bytes.bytes(), source_bytes(source).bytes()) {
            copied += bytes.len();
        }
    }
    copied
}
