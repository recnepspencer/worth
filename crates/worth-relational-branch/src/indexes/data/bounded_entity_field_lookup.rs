use worth_foundational::facade::{AspectFieldLocator, AspectValue};

use crate::identity::data::{EntityId, KindId};
use crate::snapshots::data::SnapshotHandle;

use super::{DerivedIndexGenerationId, DerivedIndexId};

/// Fixed width of the bounded relation-join lane. Complete entity-field
/// selections instead use their caller's explicit finite candidate budget.
pub const MAX_BOUNDED_INDEX_CANDIDATES: usize = 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BoundedIndexParityMode {
    Production,
    Certification,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BoundedEntityFieldLookupRequest {
    snapshot: SnapshotHandle,
    index_id: DerivedIndexId,
    entity_kind: KindId,
    field_locator: AspectFieldLocator,
    value: AspectValue,
    candidate_limit: usize,
}

impl BoundedEntityFieldLookupRequest {
    pub fn new(
        snapshot: SnapshotHandle,
        index_id: DerivedIndexId,
        entity_kind: KindId,
        field_locator: AspectFieldLocator,
        value: AspectValue,
        candidate_limit: usize,
    ) -> Result<Self, BoundedEntityFieldLookupDenial> {
        if candidate_limit == 0 || candidate_limit == usize::MAX {
            return Err(BoundedEntityFieldLookupDenial::new(
                BoundedEntityFieldLookupDenialKind::InvalidCandidateLimit,
                index_id,
            ));
        }
        Ok(Self {
            snapshot,
            index_id,
            entity_kind,
            field_locator,
            value,
            candidate_limit,
        })
    }

    pub fn snapshot(&self) -> &SnapshotHandle {
        &self.snapshot
    }

    pub const fn index_id(&self) -> DerivedIndexId {
        self.index_id
    }

    pub const fn entity_kind(&self) -> KindId {
        self.entity_kind
    }

    pub fn field_locator(&self) -> &AspectFieldLocator {
        &self.field_locator
    }

    pub fn value(&self) -> &AspectValue {
        &self.value
    }

    pub const fn candidate_limit(&self) -> usize {
        self.candidate_limit
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BoundedEntityFieldLookupOutcome {
    definition: crate::indexes::retained_definition::RetainedDerivedIndexDefinition,
    generation_id: Option<DerivedIndexGenerationId>,
    candidate_entity_ids: Vec<EntityId>,
    examined_entry_count: usize,
    overflowed: bool,
    parity_mode: BoundedIndexParityMode,
}

impl BoundedEntityFieldLookupOutcome {
    /// The exact generation read, or `None` when the exact basis certifies
    /// that the index has no entries.
    pub const fn generation_id(&self) -> Option<DerivedIndexGenerationId> {
        self.generation_id
    }

    /// The installed semantic definition selected with this bounded lookup.
    /// A later generation may refresh without changing this definition.
    pub fn retain_definition(
        &self,
    ) -> crate::indexes::retained_definition::RetainedDerivedIndexDefinition {
        self.definition.clone()
    }

    pub fn candidate_entity_ids(&self) -> &[EntityId] {
        &self.candidate_entity_ids
    }

    pub fn into_candidate_entity_ids(self) -> Vec<EntityId> {
        self.candidate_entity_ids
    }

    pub const fn examined_entry_count(&self) -> usize {
        self.examined_entry_count
    }

    pub const fn overflowed(&self) -> bool {
        self.overflowed
    }

    pub const fn parity_mode(&self) -> BoundedIndexParityMode {
        self.parity_mode
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BoundedEntityFieldLookupDenialKind {
    Execution(crate::execution::denial_cause::RelationalExecutionDenialCause),
    InvalidCandidateLimit,
    SnapshotUnavailable,
    IndexNotInstalled,
    WrongIndexKind,
    ExactGenerationUnavailable,
    CorruptIndexEntries,
    StorageParityMismatch,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BoundedEntityFieldLookupDenial {
    kind: BoundedEntityFieldLookupDenialKind,
    index_id: DerivedIndexId,
    examined_entry_count: usize,
}

/// Refusal from the exact-root admitted lookup. Native acceptance denials stay
/// distinct from the caller's cumulative Work or preparation-memory stop.
#[derive(Debug)]
pub enum BoundedEntityFieldLookupAdmissionStop<Stop> {
    Lookup(BoundedEntityFieldLookupDenial),
    Admission(Stop),
    AccountingOverflow,
    ExactBasisRequired,
}

impl<E: worth_execution::ChargedBytes> worth_execution::ChargedBytes
    for BoundedEntityFieldLookupAdmissionStop<E>
{
    fn additional_charged_bytes(&self) -> u64 {
        match self {
            Self::Admission(error) => error.additional_charged_bytes(),
            Self::Lookup(_) | Self::AccountingOverflow | Self::ExactBasisRequired => 0,
        }
    }
}

impl BoundedEntityFieldLookupDenial {
    pub const fn kind(&self) -> BoundedEntityFieldLookupDenialKind {
        self.kind
    }

    pub const fn index_id(&self) -> DerivedIndexId {
        self.index_id
    }

    pub const fn examined_entry_count(&self) -> usize {
        self.examined_entry_count
    }
}

impl std::fmt::Display for BoundedEntityFieldLookupDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "bounded entity-field lookup denied: {:?} (index {})",
            self.kind, self.index_id.0
        )
    }
}

impl std::error::Error for BoundedEntityFieldLookupDenial {}

/// Operations used by the Relational owners.
pub trait BoundedEntityFieldLookupOutcomeOwnerPort: Sized {
    fn new(
        definition: crate::indexes::retained_definition::RetainedDerivedIndexDefinition,
        generation_id: Option<DerivedIndexGenerationId>,
        candidate_entity_ids: Vec<EntityId>,
        examined_entry_count: usize,
        overflowed: bool,
        parity_mode: BoundedIndexParityMode,
    ) -> Self;
}

impl BoundedEntityFieldLookupOutcomeOwnerPort for BoundedEntityFieldLookupOutcome {
    fn new(
        definition: crate::indexes::retained_definition::RetainedDerivedIndexDefinition,
        generation_id: Option<DerivedIndexGenerationId>,
        candidate_entity_ids: Vec<EntityId>,
        examined_entry_count: usize,
        overflowed: bool,
        parity_mode: BoundedIndexParityMode,
    ) -> Self {
        Self {
            definition,
            generation_id,
            candidate_entity_ids,
            examined_entry_count,
            overflowed,
            parity_mode,
        }
    }
}

/// Operations used by the Relational owners.
pub trait BoundedEntityFieldLookupDenialOwnerPort: Sized {
    fn new(kind: BoundedEntityFieldLookupDenialKind, index_id: DerivedIndexId) -> Self;
    fn with_examined_entry_count(self, examined: usize) -> Self;
}

impl BoundedEntityFieldLookupDenialOwnerPort for BoundedEntityFieldLookupDenial {
    fn new(kind: BoundedEntityFieldLookupDenialKind, index_id: DerivedIndexId) -> Self {
        Self {
            kind,
            index_id,
            examined_entry_count: 0,
        }
    }

    fn with_examined_entry_count(mut self, examined: usize) -> Self {
        self.examined_entry_count = examined;
        self
    }
}
