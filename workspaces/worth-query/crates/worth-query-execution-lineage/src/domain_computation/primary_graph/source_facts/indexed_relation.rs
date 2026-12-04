//! Exact indexed edge membership, including an empty native equality bucket.
use super::SourceFactsAllocation;
use crate::domain_computation::primary_graph::application_attempt::WorthQuerySourceCurrentnessFailure as Failure;
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, sync::Arc};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{AspectFieldLocator, RelationDirection};
use worth_relational::facade::{
    identity::{EntityId, KindId},
    indexes::{DerivedIndexGenerationId, DerivedIndexId},
    read::{RelationalPinnedRead, RelationalRelationFieldMatch, RelationalRelationFieldMatches},
    runtime::{QueryRelationFieldWitness, RelationalRuntime},
    snapshots::SnapshotHandle,
    storage::AuthoritativeFieldComparisonKey,
    transactions::RelationalExecutionDenialCause as Cause,
};

#[derive(Debug)]
pub struct IndexedRelationObservation {
    native: QueryRelationFieldWitness,
    address: [u8; 32],
    commitment: [u8; 32],
    _payment: Arc<SourceFactsAllocation>,
}

impl IndexedRelationObservation {
    /// Preserve the lookup and its anchors exactly as the selected Native
    /// plan observed them. Only Query's identity digest is derived here.
    pub fn from_query_plan(
        execution: &ExecutionRequest<'_, '_>,
        native: QueryRelationFieldWitness,
        mut admit: impl FnMut(usize) -> Result<(), Cause>,
    ) -> Result<Arc<Self>, Cause> {
        let payment = SourceFactsAllocation::open(execution)?;
        payment.claim(
            execution,
            (worth_foundational::allocation_layout::arc_bytes::<Self>().expect("sized Arc layout"))
                as u64,
        )?;
        let scope = native.lookup();
        let key = scope.key.canonical_value_bytes();
        admit(key.len())?;
        let mut digest = Sha256::new();
        digest.update(b"worth-query:indexed-relation-selection:v1");
        digest.update(scope.index.0.to_le_bytes());
        digest.update(scope.kind.as_u32().to_le_bytes());
        digest.update([u8::from(scope.direction == RelationDirection::Reverse)]);
        digest.update((key.len() as u64).to_le_bytes());
        digest.update(key);
        digest.update((scope.anchors.len() as u64).to_le_bytes());
        for id in scope.anchors {
            admit(1)?;
            append_entity(&mut digest, *id);
        }
        let address = digest.finalize_reset().into();
        digest.update(b"worth-query:indexed-relation-observation:v1");
        digest.update(address);
        for found in native.answer().matches() {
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
            native,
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
        self.native.answer().matches()
    }
    pub fn generation(&self) -> Option<DerivedIndexGenerationId> {
        self.native.answer().generation()
    }
    pub fn index(&self) -> DerivedIndexId {
        self.native.lookup().index
    }
    pub fn kind(&self) -> KindId {
        self.native.lookup().kind
    }
    pub fn locator(&self) -> &AspectFieldLocator {
        self.native.lookup().locator
    }
    pub fn key(&self) -> &AuthoritativeFieldComparisonKey {
        self.native.lookup().key
    }
    pub fn anchors(&self) -> &BTreeSet<EntityId> {
        self.native.lookup().anchors
    }
    pub fn direction(&self) -> RelationDirection {
        self.native.lookup().direction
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
            .pin_read_capability(snapshot, &[self.index()], execution)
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
        pin.lookup_relation_field(execution, self.native.lookup(), |_| Ok(()))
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
