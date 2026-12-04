//! Independent interpretation of extent-copy WAL facts. This parser reads
//! complete fields at verified WAL boundaries and never scans user payloads.
use super::{
    families::durable_frame::{read_u32, read_u64},
    sha256::sha256,
};

use worth_store_physical_format::{
    decode_source_copy_publication, ExtentArenaRange, PersistedRecordIdentity,
    PhysicalExtentCopyIntent, PhysicalExtentCopyRecord, PhysicalExtentCopyResolutionKind,
    PhysicalRecordFormatDeclaration, SelectedRecordRouteMetadata,
};

const BINDING_DOMAIN: &[u8] = b"store.physical.mutation-attempt-binding.v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CopyIntentFact {
    pub(crate) operation: [u8; 32],
    pub(crate) lsn: u64,
    pub(crate) digest: [u8; 32],
    pub(crate) source_root: u64,
    pub(crate) extent: u64,
    pub(crate) source_generation: u64,
    pub(crate) destination_generation: u64,
    pub(crate) source: (u64, u64, u64),
    pub(crate) destination: (u64, u64, u64),
    pub(crate) record: [u8; 24],
    pub(crate) payload_bytes: u64,
    pub(crate) alignment: u64,
    pub(crate) chunk_count: u32,
    pub(crate) source_route_metadata: SelectedRecordRouteMetadata,
    pub(crate) destination_route_metadata: SelectedRecordRouteMetadata,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CopyResolutionFact {
    Cancelled {
        operation: [u8; 32],
        intent_lsn: u64,
        intent_digest: [u8; 32],
    },
    Published {
        operation: [u8; 32],
        intent_lsn: u64,
        intent_digest: [u8; 32],
        root: u64,
        publication_lsn: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CopyFinalFact {
    pub(crate) intent: CopyIntentFact,
    pub(crate) source_root: u64,
    pub(crate) result_root: u64,
    pub(crate) publication_lsn: u64,
}

/// Project the two typed forms admitted by the current extent-copy codec.
pub(crate) enum CopyEvidence {
    Intent(CopyIntentFact),
    Resolution(CopyResolutionFact),
}

impl CopyEvidence {
    pub(crate) fn decode(
        payload: &[u8],
        lsn: (u64, u64),
        format: PhysicalRecordFormatDeclaration,
    ) -> Option<Self> {
        if lsn.0 == 0 || lsn.0.checked_add(1) != Some(lsn.1) {
            return None;
        }
        match PhysicalExtentCopyRecord::decode(payload, format).ok()? {
            PhysicalExtentCopyRecord::Intent(intent) => Some(Self::Intent(CopyIntentFact::new(
                intent,
                lsn.0,
                sha256(payload),
            ))),
            PhysicalExtentCopyRecord::Resolved(resolution) => {
                let operation = resolution.operation();
                let intent_lsn = resolution.intent_lsn();
                let intent_digest = resolution.intent_digest();
                if intent_lsn >= lsn.0 {
                    return None;
                }
                let fact = match resolution.kind() {
                    PhysicalExtentCopyResolutionKind::Cancelled => CopyResolutionFact::Cancelled {
                        operation,
                        intent_lsn,
                        intent_digest,
                    },
                    PhysicalExtentCopyResolutionKind::Published {
                        root_generation,
                        publication_lsn,
                    } => CopyResolutionFact::Published {
                        operation,
                        intent_lsn,
                        intent_digest,
                        root: root_generation,
                        publication_lsn,
                    },
                };
                Some(Self::Resolution(fact))
            }
        }
    }
}

impl CopyIntentFact {
    fn new(intent: PhysicalExtentCopyIntent, lsn: u64, digest: [u8; 32]) -> Self {
        let source = intent.source();
        let destination = intent.destination();
        Self {
            operation: intent.operation(),
            lsn,
            digest,
            source_root: intent.source_root(),
            extent: source.extent().get(),
            source_generation: source.extent_generation(),
            destination_generation: destination.extent_generation(),
            source: observed_range(source.arena_range()),
            destination: observed_range(destination.arena_range()),
            record: observed_record(source.record()),
            payload_bytes: source.payload_bytes(),
            alignment: intent.alignment(),
            chunk_count: intent.chunk_count(),
            source_route_metadata: source.route_metadata(),
            destination_route_metadata: destination.route_metadata(),
        }
    }
}

pub(super) const fn observed_range(range: ExtentArenaRange) -> (u64, u64, u64) {
    (range.arena().get(), range.offset(), range.length())
}

fn observed_record(record: PersistedRecordIdentity) -> [u8; 24] {
    let mut bytes = [0; 24];
    bytes[..16].copy_from_slice(&record.allocation_epoch());
    bytes[16..].copy_from_slice(&record.ordinal().to_le_bytes());
    bytes
}

impl CopyResolutionFact {
    pub(crate) fn identity(self) -> ([u8; 32], u64, [u8; 32]) {
        match self {
            Self::Cancelled {
                operation,
                intent_lsn,
                intent_digest,
            }
            | Self::Published {
                operation,
                intent_lsn,
                intent_digest,
                ..
            } => (operation, intent_lsn, intent_digest),
        }
    }
}

impl CopyFinalFact {
    pub(crate) fn decode(
        payload: &[u8],
        store: [u8; 16],
        lsn: (u64, u64),
        format: PhysicalRecordFormatDeclaration,
    ) -> Option<Self> {
        let member = ObservedRedoMember::decode(payload, store, lsn)?;
        let (projection, recipe) =
            decode_source_copy_publication(member.redo, lsn, member.operation, format)?;
        let source_root = projection.source_root_generation();
        Some(Self {
            intent: CopyIntentFact::new(
                recipe.intent(),
                recipe.intent_lsn(),
                recipe.intent_digest(),
            ),
            source_root,
            result_root: source_root.checked_add(1)?,
            publication_lsn: lsn.0,
        })
    }
}

/// The observer checks the enclosing WAL member before passing its body to
/// the format owner. This binding is evidence of scope, not mutation custody.
pub(super) struct ObservedRedoMember<'a> {
    pub(super) operation: [u8; 32],
    pub(super) group: [u8; 32],
    pub(super) redo: &'a [u8],
}

impl<'a> ObservedRedoMember<'a> {
    pub(super) fn decode(payload: &'a [u8], store: [u8; 16], lsn: (u64, u64)) -> Option<Self> {
        let mut outer = Cursor(payload);
        let mut binding = Cursor(outer.field()?);
        let redo = outer.field()?;
        outer.end()?;
        if binding.field()? != BINDING_DOMAIN {
            return None;
        }
        let operation = binding.fixed_field(32)?.try_into().ok()?;
        if binding.fixed_field(16)? != store {
            return None;
        }
        binding.fixed_field(32)?; // durability policy
        binding.take(16)?; // lease generations
        binding.fixed_field(32)?; // caller material
        binding.fixed_field(32)?; // request fingerprint
        if binding.fixed_field(16)? != store {
            return None;
        }
        binding.take(24)?; // runtime, lifecycle and operation ordinals
        let group = binding.fixed_field(32)?.try_into().ok()?;
        let member = binding.take(8)?;
        if read_u32(member, 0) == 0 || read_u32(member, 0) > read_u32(member, 4) {
            return None;
        }
        binding.fixed_field(32)?; // membership digest
        binding.fixed_field(32)?; // member identity
        if (binding.u64()?, binding.u64()?) != lsn || binding.fixed_field(32)? != sha256(redo) {
            return None;
        }
        binding.end()?;
        Some(Self {
            operation,
            group,
            redo,
        })
    }
}

struct Cursor<'a>(&'a [u8]);
impl<'a> Cursor<'a> {
    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let result = self.0.get(..length)?;
        self.0 = &self.0[length..];
        Some(result)
    }
    fn u64(&mut self) -> Option<u64> {
        Some(read_u64(self.take(8)?, 0))
    }
    fn field(&mut self) -> Option<&'a [u8]> {
        let length = usize::try_from(self.u64()?).ok()?;
        self.take(length)
    }
    fn fixed_field(&mut self, length: usize) -> Option<&'a [u8]> {
        self.field().filter(|field| field.len() == length)
    }
    fn end(&self) -> Option<()> {
        self.0.is_empty().then_some(())
    }
}

#[cfg(test)]
#[path = "copy_evidence/tests.rs"]
mod tests;
