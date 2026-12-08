//! An immutable projection retains its digest and original backing together.
use super::SchemaAuthoritySnapshotParts;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::ops::Deref;
use std::sync::{Arc, OnceLock};

#[derive(Debug, Clone)]
pub struct SchemaAuthoritySnapshot(Arc<Projection>);

#[derive(Debug)]
struct Projection {
    parts: SchemaAuthoritySnapshotParts,
    digest: OnceLock<[u8; 32]>,
    owned_bytes: OnceLock<u64>,
    artifact_wire: Option<Vec<u8>>,
    _memory: Option<worth_execution::ExecutionMemoryReservation>,
}

impl SchemaAuthoritySnapshot {
    pub(in crate::internal_port::schema) fn from_configuration_parts(
        parts: SchemaAuthoritySnapshotParts,
    ) -> Self {
        // This projection is new and paid for by configuration. A commit
        // request can borrow the bytes, but cannot populate shared backing.
        let artifact_wire = rmp_serde::to_vec_named(&parts).ok();
        Self::new(parts, None, artifact_wire)
    }

    pub fn authored_artifact_schema_wire_if_retained(&self) -> Option<&[u8]> {
        self.0.artifact_wire.as_deref()
    }

    fn new(
        parts: SchemaAuthoritySnapshotParts,
        memory: Option<worth_execution::ExecutionMemoryReservation>,
        artifact_wire: Option<Vec<u8>>,
    ) -> Self {
        Self(Arc::new(Projection {
            parts,
            digest: OnceLock::new(),
            owned_bytes: OnceLock::new(),
            artifact_wire,
            _memory: memory,
        }))
    }

    pub(super) fn digest_for_compilation(
        &self,
        control: crate::schema::compilation_control::SchemaCompilationControl<'_, '_>,
    ) -> Result<[u8; 32], crate::execution::denial_cause::RelationalExecutionDenialCause> {
        control.checkpoint()?;
        if let Some(digest) = self.0.digest.get() {
            return Ok(*digest);
        }
        let digest = super::digest_parts_for_compilation(&self.0.parts, control)?;
        let _same_immutable_digest = self.0.digest.set(digest);
        Ok(digest)
    }

    pub fn digest(&self) -> [u8; 32] {
        *self
            .0
            .digest
            .get_or_init(|| super::digest_parts(&self.0.parts))
    }
}

impl From<SchemaAuthoritySnapshotParts> for SchemaAuthoritySnapshot {
    fn from(parts: SchemaAuthoritySnapshotParts) -> Self {
        Self::from_compiled_parts(parts, None)
    }
}
impl Deref for SchemaAuthoritySnapshot {
    type Target = SchemaAuthoritySnapshotParts;
    fn deref(&self) -> &Self::Target {
        &self.0.parts
    }
}
impl PartialEq for SchemaAuthoritySnapshot {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.digest() == other.digest()
    }
}
impl Eq for SchemaAuthoritySnapshot {}
impl Serialize for SchemaAuthoritySnapshot {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.parts.serialize(serializer)
    }
}
impl<'de> Deserialize<'de> for SchemaAuthoritySnapshot {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        SchemaAuthoritySnapshotParts::deserialize(deserializer).map(Self::from)
    }
}

/// Operations used by the Relational owners.
pub trait SchemaAuthoritySnapshotOwnerPort: Sized {
    fn shares_projection_with(&self, other: &Self) -> bool;
    fn projection_allocation_bytes(
    ) -> Result<u64, crate::execution::denial_cause::RelationalExecutionDenialCause>;
    fn from_compiled_parts(
        parts: SchemaAuthoritySnapshotParts,
        memory: Option<worth_execution::ExecutionMemoryReservation>,
    ) -> Self;
    fn owned_retained_bytes(&self) -> u64;
}

impl SchemaAuthoritySnapshotOwnerPort for SchemaAuthoritySnapshot {
    fn shares_projection_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    fn projection_allocation_bytes(
    ) -> Result<u64, crate::execution::denial_cause::RelationalExecutionDenialCause> {
        let layout = worth_foundational::allocation_layout::arc_layout(std::alloc::Layout::new::<
            Projection,
        >())
        .map_err(|_| {
            crate::execution::denial_cause::RelationalExecutionDenialCause::MemoryOverflow
        })?;
        u64::try_from(layout.size()).map_err(|_| {
            crate::execution::denial_cause::RelationalExecutionDenialCause::MemoryOverflow
        })
    }

    fn from_compiled_parts(
        parts: SchemaAuthoritySnapshotParts,
        memory: Option<worth_execution::ExecutionMemoryReservation>,
    ) -> Self {
        Self::new(parts, memory, None)
    }

    fn owned_retained_bytes(&self) -> u64 {
        *self.0.owned_bytes.get_or_init(|| {
            self.0.parts.owned_retained_bytes().saturating_add(
                self.0
                    .artifact_wire
                    .as_ref()
                    .map_or(0, |wire| wire.capacity() as u64),
            )
        })
    }
}
