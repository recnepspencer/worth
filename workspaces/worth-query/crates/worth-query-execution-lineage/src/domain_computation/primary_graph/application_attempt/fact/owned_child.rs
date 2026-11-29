//! One owner's child by key, present or absent, at its exact observed root.
//!
//! The observation names its relation, owner and key and nothing wider, so a
//! sibling key neither appears in it nor changes its comparison.
use sha2::{Digest, Sha256};
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{AspectFieldLocator, AspectValue};
use worth_relational::facade::{
    identity::{EntityId, KindId},
    indexes::DerivedIndexId,
    read::{RelationalOwnedChildAnswer, RelationalOwnedChildLookup, RelationalPinnedRead},
    runtime::{RelationalPinnedReadAdmissionDenial as PinDenial, RelationalRuntime},
    snapshots::SnapshotHandle,
    storage::AuthoritativeFieldComparisonKey,
    transactions::RelationalExecutionDenialCause as Cause,
};

use super::{
    WorthQueryApplicationObservedFact as Fact, WorthQuerySourceCurrentnessFailure as Failure,
};

/// The point one owned-child lookup reads.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OwnedChildPoint {
    pub index: DerivedIndexId,
    /// The child key's own equality index: a key write that moves a child to
    /// or from this point is announced there.
    pub key_index: DerivedIndexId,
    pub relation_kind: KindId,
    pub child_kind: KindId,
    pub locator: AspectFieldLocator,
    pub owner: EntityId,
    pub key: AspectValue,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OwnedChildObservation {
    point: OwnedChildPoint,
    child: Option<EntityId>,
}

impl OwnedChildPoint {
    pub fn lookup(&self) -> RelationalOwnedChildLookup<'_> {
        RelationalOwnedChildLookup {
            index: self.index,
            relation_kind: self.relation_kind,
            child_kind: self.child_kind,
            locator: &self.locator,
            owner: self.owner,
            key: &self.key,
        }
    }

    pub fn read_committed(
        &self,
        runtime: &RelationalRuntime,
        execution: &ExecutionRequest<'_, '_>,
        snapshot: &SnapshotHandle,
    ) -> Result<RelationalOwnedChildAnswer, Failure> {
        let pin = runtime
            .read_truth()
            .pin_read_capability(snapshot, &[self.index], execution)
            .map_err(|denial| match denial {
                PinDenial::Request(cause) => Failure::Execution(cause),
                PinDenial::SnapshotUnavailable | PinDenial::IndexNotInstalled(_) => {
                    Failure::Unavailable
                }
            })?;
        self.read_pinned(&pin, execution)
    }

    pub fn read_pinned<Phase>(
        &self,
        pin: &RelationalPinnedRead<Phase>,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<RelationalOwnedChildAnswer, Failure> {
        pin.lookup_owned_child(execution, self.lookup())
            .map_err(|cause| match cause {
                Cause::EquivalenceContractUnavailable => Failure::Unavailable,
                cause => Failure::Execution(cause),
            })
    }
}

impl OwnedChildObservation {
    pub fn fact(point: OwnedChildPoint, child: Option<EntityId>) -> Fact {
        Fact::OwnedChild {
            observation: Arc::new(Self { point, child }),
        }
    }

    pub const fn point(&self) -> &OwnedChildPoint {
        &self.point
    }

    pub const fn child(&self) -> Option<EntityId> {
        self.child
    }

    /// Re-read the exact point at another committed root.
    pub fn reobserve(
        &self,
        runtime: &RelationalRuntime,
        execution: &ExecutionRequest<'_, '_>,
        snapshot: &SnapshotHandle,
    ) -> Result<Fact, Failure> {
        let answer = self.point.read_committed(runtime, execution, snapshot)?;
        Ok(Self::fact(self.point.clone(), answer.child()))
    }

    pub fn remains_equal(
        &self,
        runtime: &RelationalRuntime,
        execution: &ExecutionRequest<'_, '_>,
        snapshot: &SnapshotHandle,
    ) -> Result<bool, Failure> {
        let answer = self.point.read_committed(runtime, execution, snapshot)?;
        Ok(answer.child() == self.child)
    }

    pub fn equal_on_pin<Phase>(
        &self,
        pin: &RelationalPinnedRead<Phase>,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<bool, Failure> {
        Ok(self.point.read_pinned(pin, execution)?.child() == self.child)
    }

    pub fn support_equal<A, B>(
        &self,
        left: &RelationalPinnedRead<A>,
        right: &RelationalPinnedRead<B>,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<bool, Failure> {
        Ok(self.point.read_pinned(left, execution)?.child()
            == self.point.read_pinned(right, execution)?.child())
    }

    /// Payload the observation owns beside its shared native generation.
    pub fn charged_bytes(&self) -> u64 {
        (size_of::<Self>() as u64)
            .saturating_add(self.point.locator.owned_allocation_capacity_bytes() as u64)
            .saturating_add(self.point.key.owned_allocation_capacity_bytes() as u64)
    }

    /// Identifies the point, independent of what it held.
    pub fn address(&self) -> [u8; 32] {
        let mut digest = Sha256::new();
        digest.update(b"worth-query:owned-child:v1");
        digest.update(self.point.index.0.to_le_bytes());
        digest.update(self.point.relation_kind.as_u32().to_le_bytes());
        digest.update(self.point.child_kind.as_u32().to_le_bytes());
        append_entity(&mut digest, self.point.owner);
        let key = AuthoritativeFieldComparisonKey::from_aspect_value(&self.point.key);
        digest.update(key.canonical_value_bytes());
        digest.finalize().into()
    }

    /// Identifies the point together with its present or absent child.
    pub fn commitment(&self) -> [u8; 32] {
        let mut digest = Sha256::new();
        digest.update(b"worth-query:owned-child-observation:v1");
        digest.update(self.address());
        match self.child {
            Some(child) => {
                digest.update([1]);
                append_entity(&mut digest, child);
            }
            None => digest.update([0]),
        }
        digest.finalize().into()
    }

    pub fn write_locator(&self, output: &mut dyn std::fmt::Write) -> std::fmt::Result {
        output.write_str("application-owned-child:")?;
        for byte in self.address() {
            write!(output, "{byte:02x}")?;
        }
        Ok(())
    }
}

fn append_entity(digest: &mut Sha256, entity: EntityId) {
    digest.update(entity.partition_value().to_le_bytes());
    digest.update(entity.local_slot_value().to_le_bytes());
    digest.update(entity.generation_value().to_le_bytes());
}
