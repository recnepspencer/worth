pub mod adjacency;
pub mod admission;
pub mod reconstruction;
pub mod request_admission;
use crate::storage::substrate::maintenance::{ReconstructionLane, ReconstructionWork};
pub mod head_commitment;
#[cfg(test)]
#[path = "partition_content/tests.rs"]
mod incremental_tests;
pub mod page_content;
pub mod record_history;
pub mod records;
pub use head_commitment::PartitionHistoryFrontiers;

use super::{PartitionMutationJournal, PartitionState};
use crate::storage::substrate::StorageAllocationVisitor;
use crate::symbols::data::{StringInterner, Symbol};
use serde::Serialize;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartitionContentDigestError {
    Request(crate::execution::denial_cause::RelationalExecutionDenialCause),
    UnresolvedContentSymbol(Symbol),
    InvalidHistoryCoverage,
    AllocationAccountingOverflow,
    Encoding,
    Execution(crate::execution::denial_cause::RelationalExecutionDenialCause),
}

impl From<crate::storage::substrate::DigestIndexError> for PartitionContentDigestError {
    fn from(error: crate::storage::substrate::DigestIndexError) -> Self {
        match error {
            crate::storage::substrate::DigestIndexError::Request(cause) => Self::Request(cause),
            _ => Self::InvalidHistoryCoverage,
        }
    }
}

/// Derived, destroyable commitment acceleration. Exact storage identities and
/// the sealed publication journal select reuse; digests grant no authority.
#[derive(Debug, Clone, Default)]
pub struct PartitionContentCommitment {
    entities: records::RecordContentIndex,
    relations: records::RecordContentIndex,
    adjacency: adjacency::AdjacencyContentIndex,
    reverse_adjacency: adjacency::AdjacencyContentIndex,
}

impl PartitionContentCommitment {
    /// Cost: journal-selected records, changed history cells and adjacency paths.
    /// A predecessor is mandatory; this entrance cannot perform a cold build.
    pub fn maintain(
        partition: &PartitionState,
        symbols: &StringInterner,
        previous: (&Self, &PartitionState, &PartitionMutationJournal),
    ) -> Result<(Self, u64), PartitionContentDigestError> {
        let (prior, old, journal) = previous;
        let mut commitment = prior.clone();
        let mut hashed = commitment.entities.update(
            &partition.entity_arena,
            &old.entity_arena,
            journal.entity_slots.iter().copied(),
            symbols,
            entity_extra,
        )?;
        hashed += commitment.relations.update(
            &partition.relation_arena,
            &old.relation_arena,
            journal.relation_slots.iter().copied(),
            symbols,
            |extra, _| hash_value(b"relation-extra", extra),
        )?;
        hashed += commitment.adjacency.update(
            &partition.adjacency,
            &old.adjacency,
            journal.adjacency_slots.iter().copied(),
        )?;
        hashed += commitment.reverse_adjacency.update(
            &partition.reverse_adjacency,
            &old.reverse_adjacency,
            journal.reverse_adjacency_slots.iter().copied(),
        )?;
        Ok((commitment, hashed))
    }

    pub fn digest(&self, partition_id: crate::identity::data::PartitionId) -> [u8; 32] {
        partition_digest(
            partition_id,
            [
                self.entities.digest(),
                self.relations.digest(),
                self.adjacency.digest(),
                self.reverse_adjacency.digest(),
            ],
        )
    }

    pub fn allocation_bytes(&self) -> u64 {
        self.entities.allocation_bytes()
            + self.relations.allocation_bytes()
            + self.adjacency.allocation_bytes()
            + self.reverse_adjacency.allocation_bytes()
    }
    pub fn visit_allocations(&self, visitor: &mut dyn StorageAllocationVisitor) {
        self.entities.visit_allocations(visitor);
        self.relations.visit_allocations(visitor);
        self.adjacency.visit_allocations(visitor);
        self.reverse_adjacency.visit_allocations(visitor);
    }
}

#[cfg(test)]
impl PartitionState {
    /// Cold reconstruction from authoritative content, never from carried hashes.
    pub fn authoritative_content_digest(
        &self,
        symbols: &StringInterner,
    ) -> Result<[u8; 32], PartitionContentDigestError> {
        PartitionContentCommitment::capture_oracle(self, symbols)
            .map(|(commitment, _)| commitment.digest(self.partition_id))
    }
}

/// The region commitment from its entity-arena, relation-arena, adjacency
/// and reverse-adjacency roots.
fn partition_digest(
    partition_id: crate::identity::data::PartitionId,
    roots: [[u8; 32]; 4],
) -> [u8; 32] {
    let [entities, relations, adjacency, reverse] = roots;
    hash_value(
        b"partition-content-v2",
        &(partition_id, entities, relations, adjacency, reverse),
    ).expect(/* Proof: this concrete tuple contains a native PartitionId(u32) and four fixed [u8; 32] arrays. Their bounded derived Serialize implementations write only native integers to the infallible Sha256Writer; no input-sized collection or custom serializer participates. */ "fixed native region digest tuple is serializable")
}

fn entity_extra(
    extra: &crate::storage::substrate::EntityExtra,
    symbols: &dyn crate::symbols::data::SymbolTextLookup,
) -> Result<[u8; 32], PartitionContentDigestError> {
    hash_value(b"entity-extra", &entity_extra_material(extra, symbols)?)
}
fn entity_extra_material<'a>(
    extra: &'a crate::storage::substrate::EntityExtra,
    symbols: &'a dyn crate::symbols::data::SymbolTextLookup,
) -> Result<impl Serialize + 'a, PartitionContentDigestError> {
    let fingerprint = extra
        .structural_fingerprint
        .map(|fingerprint| {
            symbols
                .resolve(fingerprint.family)
                .map(|family| (family, fingerprint.value))
                .ok_or(PartitionContentDigestError::UnresolvedContentSymbol(
                    fingerprint.family,
                ))
        })
        .transpose()?;
    Ok((
        fingerprint,
        &extra.lineage_id,
        extra.authoritative_aspect_state(),
    ))
}

fn hash_value(
    domain: &[u8],
    value: &impl Serialize,
) -> Result<[u8; 32], PartitionContentDigestError> {
    crate::execution::phase_observation::hash_bytes(
        crate::execution::phase_observation::HashPurpose::PartitionValue,
        b"worth.relational.partition-value.v2\0".len() + 8 + domain.len(),
    );
    let mut hash = Sha256::new();
    hash.update(b"worth.relational.partition-value.v2\0");
    hash.update((domain.len() as u64).to_be_bytes());
    hash.update(domain);
    let mut sink = Sha256Writer(&mut hash);
    let mut staged =
        worth_relational_contracts::internal_port::durability::artifact_payload_emission::staged::StagedWrite::new(&mut sink);
    rmp_serde::encode::write(&mut staged, value)
        .map_err(|_| PartitionContentDigestError::Encoding)?;
    staged
        .finish()
        .map_err(|_| PartitionContentDigestError::Encoding)?;
    Ok(hash.finalize().into())
}

struct Sha256Writer<'a>(&'a mut Sha256);

impl std::io::Write for Sha256Writer<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        crate::execution::phase_observation::hash_bytes(
            crate::execution::phase_observation::HashPurpose::PartitionValue,
            bytes.len(),
        );
        self.0.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Cold reconstruction from authoritative content, independent of carried hashes.
#[doc(hidden)]
pub trait PartitionContentFixturePort {
    fn authoritative_content_digest_for_test(
        &self,
        lane: &ReconstructionLane<'_>,
        symbols: &StringInterner,
    ) -> Result<[u8; 32], PartitionContentDigestError>;
}
impl PartitionContentFixturePort for PartitionState {
    fn authoritative_content_digest_for_test(
        &self,
        lane: &ReconstructionLane<'_>,
        symbols: &StringInterner,
    ) -> Result<[u8; 32], PartitionContentDigestError> {
        PartitionContentCommitment::capture_fixture(lane, self, symbols)
            .map(|(commitment, _)| commitment.digest(self.partition_id))
    }
}

#[cfg(test)]
mod tests {
    use serde::Serialize;
    use sha2::{Digest, Sha256};

    use super::{hash_value, PartitionContentDigestError};
    use crate::config::data::{AdjacencyBackend, AdjacencyPolicy};
    use crate::identity::data::{KindId, PartitionId, RelationId};
    use crate::storage::overlay::PartitionState;
    use crate::storage::partition::AdjacencySet;
    use crate::storage::substrate::{EntityArena, RelationArena};
    use crate::symbols::data::StringInterner;

    #[test]
    fn streamed_content_value_hash_matches_buffered_canonical_encoding() {
        fn buffered<T: Serialize>(domain: &[u8], value: &T) -> [u8; 32] {
            let mut hash = Sha256::new();
            hash.update(b"worth.relational.partition-value.v2\0");
            hash.update((domain.len() as u64).to_be_bytes());
            hash.update(domain);
            hash.update(rmp_serde::to_vec(value).unwrap());
            hash.finalize().into()
        }

        let records = vec![
            (Some(1_u64), vec!["alpha".to_owned(), "beta".to_owned()]),
            (None, vec!["unicode-λ".to_owned()]),
        ];
        let revisions = std::collections::BTreeMap::from([
            ("field-a", (3_u64, false)),
            ("field-b", (8_u64, true)),
        ]);
        assert_eq!(
            hash_value(b"record", &records).unwrap(),
            buffered(b"record", &records)
        );
        assert_eq!(
            hash_value(b"metadata", &revisions).unwrap(),
            buffered(b"metadata", &revisions)
        );
        assert_eq!(hash_value(b"", &0_u64).unwrap(), buffered(b"", &0_u64));
        assert_ne!(
            hash_value(b"record", &records).unwrap(),
            hash_value(b"extra", &records).unwrap()
        );
    }

    #[test]
    fn derived_adjacency_caches_cannot_change_truth_digest() {
        let policy = AdjacencyPolicy {
            backend: AdjacencyBackend::InlineSmallDegreeAdjacency,
            small_degree_inline_capacity: 0,
        };
        let mut partition = PartitionState {
            partition_id: PartitionId(5),
            adjacency_policy: policy.clone(),
            relation_overlay_is_sparse: false,
            entity_arena: EntityArena::with_capacity(0),
            relation_arena: RelationArena::with_capacity(0),
            adjacency: vec![AdjacencySet::new(&policy)].into(),
            reverse_adjacency: Default::default(),
        };
        let symbols = StringInterner::default();
        let baseline_digest = partition.authoritative_content_digest(&symbols).unwrap();
        let baseline_inventory = partition.allocation_inventory().unwrap();

        partition
            .adjacency
            .get_mut(0)
            .unwrap()
            .index_historical_kind(KindId(9), RelationId::new(PartitionId(5), 4, 1));
        let perturbed_inventory = partition.allocation_inventory().unwrap();

        assert_eq!(
            partition.authoritative_content_digest(&symbols).unwrap(),
            baseline_digest
        );
        assert_eq!(
            perturbed_inventory.authoritative_bytes,
            baseline_inventory.authoritative_bytes
        );
        assert_eq!(perturbed_inventory.allocator_bookkeeping_bytes, 0);
        assert!(perturbed_inventory.optional_cache_bytes > baseline_inventory.optional_cache_bytes);
    }
    #[test]
    fn content_hash_refuses_a_serializer_failure() {
        struct Refused;
        impl serde::Serialize for Refused {
            fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
                Err(serde::ser::Error::custom("fixture encoding refusal"))
            }
        }
        assert_eq!(
            hash_value(b"metadata", &Refused),
            Err(PartitionContentDigestError::Encoding)
        );
    }
}
