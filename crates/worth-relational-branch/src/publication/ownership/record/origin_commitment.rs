//! A carried immutable commitment path and canonical leaf bytes.
use super::origin_entries::{self, EntryKey, OriginEntryRef};
use crate::history::data::CanonicalRequiredOutputOrigin;
use crate::publication::ownership::read_request::{checkpoint, request};
use crate::transactions::data::outcomes::transaction_commit_error::{
    origin_denial, TransactionCommitError,
};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use worth_execution::{
    ExecutionMemoryReservation, ExecutionOrderedMap, ExecutionOrderedMapDenial, ExecutionRequest,
    MapKernelContext,
};
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_relational_contracts::internal_port::durability::artifact_payload_emission::funded::{
    FundedBytes, FundedEmissionDenial, FundedWriter,
};
use worth_relational_contracts::internal_port::execution::{
    denial_cause::RelationalExecutionDenialCause as Cause,
    phase_observation::{self, HashPurpose},
};
use worth_relational_storage::internal_port::storage::substrate::digest_index::{
    DigestIndex, DigestIndexError,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OriginRoots {
    members: CanonicalDigestId,
    relations: CanonicalDigestId,
}

impl OriginRoots {
    pub(crate) fn new(members: [u8; 32], relations: [u8; 32]) -> Self {
        Self {
            members: CanonicalDigestId::new(members),
            relations: CanonicalDigestId::new(relations),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct OriginCommitment {
    members: DigestIndex,
    relations: DigestIndex,
    leaves: ExecutionOrderedMap<EntryKey, Arc<OriginLeaf>>,
}

#[derive(Debug)]
struct OriginLeaf {
    bytes: FundedBytes,
    _funding: Option<ExecutionMemoryReservation>,
}

impl OriginCommitment {
    pub fn roots(&self) -> OriginRoots {
        OriginRoots::new(self.members.digest(), self.relations.digest())
    }

    pub fn count(&self) -> usize {
        self.leaves.len()
    }

    pub fn navigation_work(&self) -> u64 {
        2 * u64::from((self.count() + 1).ilog2()) + 2
    }

    pub fn bytes(&self, key: EntryKey) -> Option<&[u8]> {
        self.leaves.get(&key).map(|leaf| leaf.bytes.bytes())
    }

    /// Compare actual canonical semantics, hashing only new entry bytes and
    /// their Patricia paths. The caller supplies its already authenticated base.
    pub fn advance(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        context: &mut MapKernelContext<'_, '_>,
        previous: Option<&CanonicalRequiredOutputOrigin>,
        candidate: &CanonicalRequiredOutputOrigin,
        purpose: HashPurpose,
    ) -> Result<Self, TransactionCommitError> {
        if !candidate
            .members
            .windows(2)
            .all(|pair| pair[0].id < pair[1].id)
            || !candidate
                .relations
                .windows(2)
                .all(|pair| pair[0].id < pair[1].id)
            || !candidate
                .outputs
                .iter()
                .copied()
                .eq(candidate.members.iter().map(|member| member.id))
        {
            return Err(origin_denial(
                "current origin requires ordered, exact membership",
            ));
        }
        let mut next = self.clone();
        let visits = previous
            .map_or(0, |origin| origin.members.len() + origin.relations.len())
            .saturating_add(candidate.members.len())
            .saturating_add(candidate.relations.len());
        checkpoint(context, visits as u64)?;
        origin_entries::changes(previous, candidate, |key, changed| {
            next.replace(execution, context, key, changed, purpose)
        })?;
        Ok(next)
    }

    pub(super) fn replace(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        context: &mut MapKernelContext<'_, '_>,
        key: EntryKey,
        entry: Option<OriginEntryRef<'_>>,
        purpose: HashPurpose,
    ) -> Result<(), TransactionCommitError> {
        // A Patricia path has at most one node per bit. Leaf bytes are
        // separately charged by the funded encoder and digest.
        checkpoint(context, 129)?;
        let digest = if let Some(entry) = entry {
            let leaf = encode(execution, context, entry)?;
            let bytes = leaf.bytes.bytes();
            checkpoint(context, bytes.len() as u64)?;
            phase_observation::hash_bytes(purpose, bytes.len());
            let digest = Sha256::digest(bytes).into();
            self.leaves
                .insert_cloned_native_for_request(&key, &Arc::new(leaf), *execution)
                .map_err(allocation)?;
            Some(digest)
        } else {
            self.leaves
                .remove_for_request(&key, *execution)
                .map_err(allocation)?;
            None
        };
        let (tree, key_bits) = match key {
            EntryKey::Member(key) => (&mut self.members, key),
            EntryKey::Relation(key) => (&mut self.relations, key),
        };
        phase_observation::with_content_index_hash_purpose(purpose, || {
            tree.set_for_request(key_bits, digest, execution)?;
            tree.digest();
            Ok::<_, DigestIndexError>(())
        })
        .map_err(|stop| match stop {
            DigestIndexError::Request(cause) => request(cause),
            _ => origin_denial("current origin commitment has an invalid path"),
        })
    }
}

fn encode(
    execution: &ExecutionRequest<'_, '_>,
    context: &mut MapKernelContext<'_, '_>,
    entry: OriginEntryRef<'_>,
) -> Result<OriginLeaf, TransactionCommitError> {
    let bytes = worth_foundational::allocation_layout::arc_bytes::<OriginLeaf>()
        .expect("sized origin leaf backing");
    let funding = execution
        .reserve_retained_memory(bytes as u64)
        .map_err(request)?;
    let scratch = execution.reserve_retained_memory(0).map_err(request)?;
    let mut writer = FundedWriter::new(scratch, context);
    if entry.key().write(&mut writer).is_err()
        || serde_json::to_writer(&mut writer, &entry).is_err()
    {
        return Err(writer.into_refusal().map_or_else(
            || origin_denial("current origin entry could not be encoded"),
            emission,
        ));
    }
    Ok(OriginLeaf {
        bytes: writer.finish().map_err(emission)?,
        _funding: funding,
    })
}

fn allocation(denial: ExecutionOrderedMapDenial) -> TransactionCommitError {
    request(match denial {
        ExecutionOrderedMapDenial::Request(stop) => stop.into(),
        ExecutionOrderedMapDenial::CapacityOverflow => Cause::ChargedBytesOverflow,
        ExecutionOrderedMapDenial::Allocation(cause) => match cause.classify() {
            worth_execution::ExecutionAllocationDenialClass::Request(stop) => stop.into(),
            worth_execution::ExecutionAllocationDenialClass::Physical(_) => Cause::AllocationFailed,
        },
    })
}

fn emission(denial: FundedEmissionDenial) -> TransactionCommitError {
    request(match denial {
        FundedEmissionDenial::Request(stop) => stop.into(),
        FundedEmissionDenial::AllocationFailed => Cause::AllocationFailed,
        FundedEmissionDenial::LayoutOverflow => Cause::ChargedBytesOverflow,
        FundedEmissionDenial::Backing(cause) => match cause.classify() {
            worth_execution::ExecutionAllocationDenialClass::Request(stop) => stop.into(),
            worth_execution::ExecutionAllocationDenialClass::Physical(_) => Cause::AllocationFailed,
        },
    })
}
