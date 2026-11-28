//! Canonical walk facts and the established named source commitment encoding.
use super::PinnedStructuralWalk;
use crate::identity::data::EntityId;
use sha2::{Digest, Sha256};
use worth_foundational::facade::RelationDirection;

impl PinnedStructuralWalk {
    /// Digest the canonical scope and complete structural facts in O(visits + edges).
    /// The digest can describe evidence, while currentness still compares facts.
    pub fn canonical_commitment_digest(&self) -> [u8; 32] {
        let result = self.commitment_digest(
            b"worth-relational:complete-structural-walk:v1",
            None,
            || Ok::<_, std::convert::Infallible>(()),
        );
        result.unwrap_or_else(|never| match never {})
    }

    /// Commit the canonical walk under its caller's logical relation name.
    /// Polls before each root, visit and edge, and before returning the digest.
    pub fn named_commitment_digest<E>(
        &self,
        domain: &[u8],
        relation: &str,
        poll: impl FnMut() -> Result<(), E>,
    ) -> Result<[u8; 32], E> {
        self.commitment_digest(domain, Some(relation), poll)
    }

    fn commitment_digest<E>(
        &self,
        domain: &[u8],
        relation: Option<&str>,
        mut poll: impl FnMut() -> Result<(), E>,
    ) -> Result<[u8; 32], E> {
        let mut digest = Sha256::new();
        digest.update(domain);
        if let Some(relation) = relation {
            digest.update((relation.len() as u64).to_be_bytes());
            digest.update(relation.as_bytes());
        }
        digest.update(self.entity_kind.as_u32().to_be_bytes());
        digest.update(self.relation_kind.as_u32().to_be_bytes());
        digest.update([u8::from(self.direction == RelationDirection::Reverse)]);
        digest.update((self.root_count as u64).to_be_bytes());
        for root in &self.visits[..self.root_count] {
            poll()?;
            entity(&mut digest, root.entity.entity_id);
        }
        digest.update((self.visits.len() as u64).to_be_bytes());
        for visit in &self.visits {
            poll()?;
            entity(&mut digest, visit.entity.entity_id);
            entity(&mut digest, visit.root);
            digest.update(visit.entity.kind_id.as_u32().to_be_bytes());
            digest.update((visit.distance as u64).to_be_bytes());
            // Successful walks contain only live records.
            digest.update([1]);
        }
        digest.update((self.relations.len() as u64).to_be_bytes());
        for edge in &self.relations {
            poll()?;
            digest.update(edge.relation_id.partition_value().to_be_bytes());
            digest.update(edge.relation_id.local_slot_value().to_be_bytes());
            digest.update(edge.relation_id.generation_value().to_be_bytes());
            digest.update(edge.kind_id.as_u32().to_be_bytes());
            entity(&mut digest, edge.source);
            entity(&mut digest, edge.target);
            digest.update([1]);
        }
        poll()?;
        Ok(digest.finalize().into())
    }
}

fn entity(digest: &mut Sha256, entity: EntityId) {
    digest.update(entity.partition_value().to_be_bytes());
    digest.update(entity.local_slot_value().to_be_bytes());
    digest.update(entity.generation_value().to_be_bytes());
}
