//! Exact indexed edge membership, including an empty native equality bucket.
use super::SourceFactsAllocation;
use crate::domain_computation::primary_graph::application_attempt::WorthQuerySourceCurrentnessFailure as Failure;
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, sync::Arc};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{AspectFieldLocator, AspectValue, RelationDirection};
use worth_relational::facade::{
    identity::{EntityId, KindId},
    indexes::{DerivedIndexGenerationId, DerivedIndexId},
    read::{
        RelationalPinnedRead, RelationalRelationFieldLookup, RelationalRelationFieldMatch,
        RelationalRelationFieldMatches,
    },
    runtime::RelationalRuntime,
    snapshots::SnapshotHandle,
    storage::AuthoritativeFieldComparisonKey,
    transactions::RelationalExecutionDenialCause as Cause,
};

/// Descriptive installed query operands. The selected Native pin issues the answer.
pub struct RelationFieldSelection<'a> {
    pub index: DerivedIndexId,
    pub kind: KindId,
    pub locator: &'a AspectFieldLocator,
    pub value: &'a AspectValue,
    pub direction: RelationDirection,
}

#[derive(Debug)]
pub struct IndexedRelationObservation {
    index: DerivedIndexId,
    kind: KindId,
    locator: AspectFieldLocator,
    key: AuthoritativeFieldComparisonKey,
    direction: RelationDirection,
    anchors: BTreeSet<EntityId>,
    answer: RelationalRelationFieldMatches,
    address: [u8; 32],
    commitment: [u8; 32],
    _payment: Arc<SourceFactsAllocation>,
}

impl IndexedRelationObservation {
    /// O(anchors + lookup work) with ordered, unique anchors supplied by the caller.
    pub fn read<Phase>(
        pin: &RelationalPinnedRead<Phase>,
        execution: &ExecutionRequest<'_, '_>,
        selection: RelationFieldSelection<'_>,
        anchors: impl Iterator<Item = EntityId> + ExactSizeIterator,
        mut admit: impl FnMut(usize) -> Result<(), Cause>,
    ) -> Result<Arc<Self>, Cause> {
        let payment = SourceFactsAllocation::open(execution)?;
        let bytes =
            AuthoritativeFieldComparisonKey::required_encoded_capacity_bytes(selection.value)
                .ok_or(Cause::ChargedBytesOverflow)?;
        payment.claim(execution, bytes)?;
        payment.claim(
            execution,
            selection.locator.owned_allocation_capacity_bytes() as u64,
        )?;
        payment.claim_tree_copy::<EntityId>(execution, anchors.len())?;
        payment.claim(
            execution,
            (size_of::<Self>() + 2 * size_of::<usize>()) as u64,
        )?;
        let mut frontier = BTreeSet::new();
        for anchor in anchors {
            admit(1)?;
            frontier.insert(anchor);
        }
        let key = AuthoritativeFieldComparisonKey::from_aspect_value(selection.value);
        let scope = RelationalRelationFieldLookup {
            index: selection.index,
            kind: selection.kind,
            locator: selection.locator,
            key: &key,
            direction: selection.direction,
            anchors: &frontier,
        };
        let answer = pin.lookup_relation_field(execution, scope, &mut admit)?;
        let mut digest = Sha256::new();
        digest.update(b"worth-query:indexed-relation-selection:v1");
        digest.update(selection.index.0.to_le_bytes());
        digest.update(selection.kind.as_u32().to_le_bytes());
        digest.update([u8::from(selection.direction == RelationDirection::Reverse)]);
        digest.update(bytes.to_le_bytes());
        digest.update(key.canonical_value_bytes());
        digest.update((frontier.len() as u64).to_le_bytes());
        for id in &frontier {
            admit(1)?;
            append_entity(&mut digest, *id);
        }
        let address = digest.finalize_reset().into();
        digest.update(b"worth-query:indexed-relation-observation:v1");
        digest.update(address);
        for found in answer.matches() {
            admit(1)?;
            let relation = found.relation;
            digest.update(relation.relation_id.partition_value().to_le_bytes());
            digest.update(relation.relation_id.local_slot_value().to_le_bytes());
            digest.update(relation.relation_id.generation_value().to_le_bytes());
            append_entity(&mut digest, relation.source);
            append_entity(&mut digest, relation.target);
            digest.update(found.field_revision.version().as_u64().to_le_bytes());
            if let Some(kind) = found.counterpart_kind {
                digest.update([1]);
                digest.update(kind.as_u32().to_le_bytes());
            } else {
                digest.update([0]);
            }
        }
        Ok(Arc::new(Self {
            index: selection.index,
            kind: selection.kind,
            locator: selection.locator.clone(),
            key,
            direction: selection.direction,
            anchors: frontier,
            answer,
            address,
            commitment: digest.finalize().into(),
            _payment: payment,
        }))
    }

    pub fn address(&self) -> &[u8; 32] {
        &self.address
    }
    pub fn commitment(&self) -> [u8; 32] {
        self.commitment
    }
    pub fn matches(&self) -> &[RelationalRelationFieldMatch] {
        self.answer.matches()
    }
    pub fn generation(&self) -> Option<DerivedIndexGenerationId> {
        self.answer.generation()
    }
    pub fn index(&self) -> DerivedIndexId {
        self.index
    }
    pub fn kind(&self) -> KindId {
        self.kind
    }
    pub fn locator(&self) -> &AspectFieldLocator {
        &self.locator
    }
    pub fn key(&self) -> &AuthoritativeFieldComparisonKey {
        &self.key
    }
    pub fn anchors(&self) -> &BTreeSet<EntityId> {
        &self.anchors
    }
    pub fn direction(&self) -> RelationDirection {
        self.direction
    }

    pub fn remains_equal(
        &self,
        runtime: &RelationalRuntime,
        execution: &ExecutionRequest<'_, '_>,
        snapshot: &SnapshotHandle,
    ) -> Result<bool, Failure> {
        use worth_relational::facade::runtime::RelationalPinnedReadAdmissionDenial as Pin;
        let pin = runtime
            .read_truth()
            .pin_read_capability(snapshot, &[self.index], execution)
            .map_err(|stop| match stop {
                Pin::Request(stop) => Failure::Execution(stop),
                _ => Failure::Unavailable,
            })?;
        self.equal_on_pin(&pin, execution)
    }

    pub fn equal_on_pin<Phase>(
        &self,
        pin: &RelationalPinnedRead<Phase>,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<bool, Failure> {
        Ok(self.observe(pin, execution)?.matches() == self.matches())
    }

    pub fn support_equal<A, B>(
        &self,
        left: &RelationalPinnedRead<A>,
        right: &RelationalPinnedRead<B>,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<bool, Failure> {
        Ok(self.observe(left, execution)?.matches() == self.observe(right, execution)?.matches())
    }

    fn observe<Phase>(
        &self,
        pin: &RelationalPinnedRead<Phase>,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<RelationalRelationFieldMatches, Failure> {
        pin.lookup_relation_field(
            execution,
            RelationalRelationFieldLookup {
                index: self.index,
                kind: self.kind,
                locator: &self.locator,
                key: &self.key,
                direction: self.direction,
                anchors: &self.anchors,
            },
            |_| Ok(()),
        )
        .map_err(Failure::Execution)
    }

    pub fn write_locator(&self, output: &mut dyn std::fmt::Write) -> std::fmt::Result {
        output.write_str("application-indexed-relation:")?;
        for byte in self.address {
            write!(output, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl PartialEq for IndexedRelationObservation {
    fn eq(&self, other: &Self) -> bool {
        self.address == other.address && self.matches() == other.matches()
    }
}
impl Eq for IndexedRelationObservation {}

fn append_entity(digest: &mut Sha256, entity: EntityId) {
    digest.update(entity.partition_value().to_le_bytes());
    digest.update(entity.local_slot_value().to_le_bytes());
    digest.update(entity.generation_value().to_le_bytes());
}
