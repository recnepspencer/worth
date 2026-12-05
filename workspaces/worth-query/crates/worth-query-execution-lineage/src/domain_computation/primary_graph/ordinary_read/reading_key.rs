//! The exact bytes one kept answer is filed under.

use super::reading::WorthQueryReadingMeta;
use super::reading_memo::{WorthQueryReadingDisclosure, WorthQueryReadingMemo};
use crate::basis::WorthQueryProductBranchLease;
use crate::ports::AdmittedOperationPort;
use serde::Serialize;
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_query_declaration::facade::application_operation::application_canonical_value_bytes;
use worth_query_declaration::facade::application_schema::{
    ApplicationSchema, ApplicationValueEncodeDenial,
};
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_relational::facade::identity::EntityId;
use worth_runtime_world::facade::ProductBranchIncarnation;

/// The World occurrence is an exact part of the memo address, including its
/// owning Home incarnation. A Relational branch can back several products.
#[derive(Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct ReadingMemoAddress {
    occurrence: ProductBranchIncarnation,
    request: Vec<u8>,
}

impl ReadingMemoAddress {
    pub(super) fn retained_bytes(&self) -> usize {
        use worth_foundational::allocation_layout::{arc_bytes, vec_bytes};
        arc_bytes::<Self>()
            .expect("reading memo key layout")
            .saturating_add(vec_bytes::<u8>(self.request.capacity()).expect("live key layout"))
    }
}

/// What one kept answer answers: these parts, whole and length-prefixed, so
/// no two requests that differ anywhere share a key.
pub(super) struct ReadingMemoKey<'a, A, Parameters> {
    pub(super) installation: CanonicalDigestId,
    pub(super) memo: WorthQueryReadingMemo,
    pub(super) admission: &'a A,
    pub(super) product: &'a WorthQueryProductBranchLease,
    pub(super) parameters: &'a Parameters,
}

impl<A: AdmittedOperationPort, Parameters: Serialize> ReadingMemoKey<'_, A, Parameters> {
    /// Complexity: O(key bytes).
    pub(super) fn address<S: ApplicationSchema, R: WorthQueryReadingMeta<S>>(
        &self,
    ) -> Result<ReadingMemoAddress, ApplicationValueEncodeDenial> {
        let relational = self.product.relational_basis().observation();
        let branch = relational.identity();
        let occurrence = self.product.observation().lifecycle_incarnation();
        let mut key = Vec::new();
        part(&mut key, R::IDENTITY.as_bytes());
        part(&mut key, &R::VERSION.to_be_bytes());
        part(&mut key, self.installation.bytes());
        part(&mut key, &branch.runtime_instance_id().to_be_bytes());
        part(&mut key, branch.branch_id().0.as_bytes());
        match self.memo.disclosure() {
            WorthQueryReadingDisclosure::Admitted => part(&mut key, &[]),
            WorthQueryReadingDisclosure::Principal => {
                part(&mut key, &entity(self.admission.principal_entity_id()));
            }
        }
        part(&mut key, &entity(self.admission.scope_entity_id()));
        part(
            &mut key,
            &application_canonical_value_bytes(self.parameters)?,
        );
        Ok(ReadingMemoAddress {
            occurrence,
            request: key,
        })
    }
}

fn part(key: &mut Vec<u8>, bytes: &[u8]) {
    key.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
    key.extend_from_slice(bytes);
}

/// Every component of an entity identity, generation included.
pub(super) fn entity(identity: EntityId) -> [u8; 16] {
    let mut bytes = [0; 16];
    bytes[..4].copy_from_slice(&identity.partition_value().to_be_bytes());
    bytes[4..12].copy_from_slice(&identity.local_slot_value().to_be_bytes());
    bytes[12..].copy_from_slice(&identity.generation_value().to_be_bytes());
    bytes
}
