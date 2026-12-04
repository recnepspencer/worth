use serde::{Deserialize, Serialize};
use worth_foundational::facade::{BoundaryProtocolIdentity, BoundaryProtocolVersion};

use crate::errors::data::{ErrorContext, ErrorOperation, RelationalSubsystem, SuggestedFix};
use crate::history::data::history_policy::HistoryDriftClass;
use crate::identity::data::KindId;
use crate::schema::data::{
    ContractId, DescriptorCanonicalBasisVersion, DescriptorSemanticsVersion,
    SchemaBoundaryFingerprint, SchemaVersionId,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecoveryFailureClass {
    SchemaMismatch,
    /// A retained canonical record was written in a different format.
    RequiredRecordFormat {
        record: BoundaryProtocolIdentity,
        found: BoundaryProtocolVersion,
        required: BoundaryProtocolVersion,
    },
    /// The runtime declares a schema registry other than the one its
    /// recovered main branch head records (D5). Only a durable schema
    /// transition changes the schema a home serves.
    DeclaredSchemaMismatch,
    ProfileMismatch,
    RuntimeNameMismatch,
    CorruptCheckpoint,
    /// The branch-root image uses another undeployed commitment grammar.
    UnsupportedBranchRootImageVersion {
        found: u16,
        supported: u16,
    },
    /// The native checkpoint frame names an obsolete (or future) checkpoint
    /// grammar. Refused before any body byte is parsed: no dual-format reader.
    UnsupportedCheckpointVersion {
        found: u16,
        supported: u16,
    },
    /// A canonical commit artifact a medium returned did not readmit.
    CorruptCanonicalArtifact,
    /// A medium's tail skipped or repeated a position after the checkpoint.
    NonContiguousCanonicalTail,
    /// A branch transition artifact a medium returned did not readmit.
    CorruptBranchTransitionArtifact,
    /// A medium's branch transition tail skipped or repeated a sequence after
    /// the checkpoint, or a transition follows a position out of order or
    /// beyond the recovered commit head.
    NonContiguousBranchTransitionTail,
    UnsupportedLegacySemantics,
    MissingAuthoritativeParentClosure,
    ReplayFailure,
    DurableIoFailure,
    ColdStorageUnavailable,
    CheckpointPublicationInFlight,
    PerformedPublicationRequiresSettlement,
    CheckpointSizeOverflow,
    CheckpointAllocationUnavailable,
    CheckpointFrameSizeMismatch,
    /// Retained entity selection requires its original live historical basis.
    UnsupportedRetainedEntitySelectionReplay,
    /// Owned graph selection retains original live source custody.
    UnsupportedOwnedGraphSelectionReplay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RelationIntegrityContractFamily {
    EndpointKind,
    Cardinality,
    Uniqueness,
    Symmetry,
    EndpointDeletionIntegrity,
    Aggregate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecoveryAuthorityContinuityMismatch {
    SchemaRegistryShape {
        expected_primary_schema_version: SchemaVersionId,
        found_primary_schema_version: SchemaVersionId,
        expected_entity_kind_count: usize,
        found_entity_kind_count: usize,
        expected_relation_kind_count: usize,
        found_relation_kind_count: usize,
    },
    EntityAspectPlanRevision {
        kind_id: KindId,
        kind_name: String,
        expected_revision: u128,
        found_revision: u128,
    },
    RelationAspectPlanRevision {
        kind_id: KindId,
        kind_name: String,
        expected_revision: u128,
        found_revision: u128,
    },
    RelationIntegrityPlanRevision {
        kind_id: KindId,
        kind_name: String,
        contract_family: RelationIntegrityContractFamily,
        expected_revision: u128,
        found_revision: u128,
        expected_contract_ids: Vec<ContractId>,
        found_contract_ids: Vec<ContractId>,
    },
    RuntimeProfile {
        expected: String,
        found: String,
    },
    RuntimeName {
        expected: String,
        found: String,
    },
    DescriptorSemanticsVersion {
        expected: DescriptorSemanticsVersion,
        found: DescriptorSemanticsVersion,
    },
    DescriptorCanonicalBasisVersion {
        expected: DescriptorCanonicalBasisVersion,
        found: DescriptorCanonicalBasisVersion,
    },
    SchemaTransitionArtifact {
        commit_id: u64,
        detail: String,
    },
    ContinuationDescriptor {
        commit_id: u64,
        boundary_fingerprint: Option<SchemaBoundaryFingerprint>,
        detail: String,
    },
    ReconciliationDescriptor {
        commit_id: u64,
        detail: String,
    },
    SchemaLineage {
        commit_id: u64,
        detail: String,
    },
}

impl RecoveryAuthorityContinuityMismatch {
    pub fn summary(&self) -> String {
        match self {
            Self::SchemaRegistryShape {
                expected_primary_schema_version,
                found_primary_schema_version,
                expected_entity_kind_count,
                found_entity_kind_count,
                expected_relation_kind_count,
                found_relation_kind_count,
            } => format!(
                "schema basis mismatch: expected primary schema version {}, found {}; expected entity kinds {}, found {}; expected relation kinds {}, found {}",
                expected_primary_schema_version.0,
                found_primary_schema_version.0,
                expected_entity_kind_count,
                found_entity_kind_count,
                expected_relation_kind_count,
                found_relation_kind_count
            ),
            Self::EntityAspectPlanRevision {
                kind_id,
                kind_name,
                expected_revision,
                found_revision,
            } => format!(
                "entity aspect plan revision mismatch for {} ({}) expected {} found {}",
                kind_name, kind_id.0, expected_revision, found_revision
            ),
            Self::RelationAspectPlanRevision {
                kind_id,
                kind_name,
                expected_revision,
                found_revision,
            } => format!(
                "relation aspect plan revision mismatch for {} ({}) expected {} found {}",
                kind_name, kind_id.0, expected_revision, found_revision
            ),
            Self::RelationIntegrityPlanRevision {
                kind_id,
                kind_name,
                contract_family,
                expected_revision,
                found_revision,
                expected_contract_ids,
                found_contract_ids,
            } => format!(
                "relation integrity plan revision mismatch for {} ({}) family {:?} expected {} found {} expected contracts {:?} found {:?}",
                kind_name,
                kind_id.0,
                contract_family,
                expected_revision,
                found_revision,
                expected_contract_ids,
                found_contract_ids
            ),
            Self::RuntimeProfile { expected, found } => {
                format!("runtime profile mismatch expected {expected} found {found}")
            }
            Self::RuntimeName { expected, found } => {
                format!("runtime name mismatch expected {expected} found {found}")
            }
            Self::DescriptorSemanticsVersion { expected, found } => format!(
                "descriptor semantics version mismatch expected {} found {}",
                expected.0, found.0
            ),
            Self::DescriptorCanonicalBasisVersion { expected, found } => format!(
                "descriptor canonical basis version mismatch expected {} found {}",
                expected.0, found.0
            ),
            Self::SchemaTransitionArtifact { commit_id, detail } => {
                format!("schema transition artifact mismatch at commit {commit_id}: {detail}")
            }
            Self::ContinuationDescriptor {
                commit_id,
                boundary_fingerprint,
                detail,
            } => format!(
                "schema continuation descriptor mismatch at commit {commit_id} boundary {:?}: {detail}",
                boundary_fingerprint
            ),
            Self::ReconciliationDescriptor { commit_id, detail } => {
                format!("schema reconciliation descriptor mismatch at commit {commit_id}: {detail}")
            }
            Self::SchemaLineage { commit_id, detail } => {
                format!("schema lineage mismatch at commit {commit_id}: {detail}")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DurabilityError {
    pub class: RecoveryFailureClass,
    pub detail: String,
    pub history_drift_class: Option<HistoryDriftClass>,
    pub authority_continuity_mismatch: Option<RecoveryAuthorityContinuityMismatch>,
    pub storage_unavailable:
        Option<crate::storage::data::storage_unavailable::RelationalStorageUnavailable>,
    pub context: ErrorContext,
}

impl DurabilityError {
    pub fn new(class: RecoveryFailureClass, detail: impl Into<String>) -> Self {
        let suggested_fix = match class {
            RecoveryFailureClass::RequiredRecordFormat { .. } => {
                Some(SuggestedFix::ValidateSchemaRegistration)
            }
            RecoveryFailureClass::CheckpointSizeOverflow
            | RecoveryFailureClass::CheckpointAllocationUnavailable
            | RecoveryFailureClass::UnsupportedRetainedEntitySelectionReplay
            | RecoveryFailureClass::UnsupportedOwnedGraphSelectionReplay
            | RecoveryFailureClass::CheckpointFrameSizeMismatch => None,
            _ => Some(SuggestedFix::RepairDurableStore),
        };
        let operation = match class {
            RecoveryFailureClass::DurableIoFailure
            | RecoveryFailureClass::ColdStorageUnavailable => ErrorOperation::ReadDurableStore,
            RecoveryFailureClass::CheckpointPublicationInFlight
            | RecoveryFailureClass::PerformedPublicationRequiresSettlement
            | RecoveryFailureClass::CheckpointSizeOverflow
            | RecoveryFailureClass::CheckpointAllocationUnavailable
            | RecoveryFailureClass::CheckpointFrameSizeMismatch => {
                ErrorOperation::WriteDurableStore
            }
            RecoveryFailureClass::CorruptCheckpoint
            | RecoveryFailureClass::UnsupportedBranchRootImageVersion { .. }
            | RecoveryFailureClass::UnsupportedCheckpointVersion { .. }
            | RecoveryFailureClass::CorruptCanonicalArtifact
            | RecoveryFailureClass::NonContiguousCanonicalTail
            | RecoveryFailureClass::CorruptBranchTransitionArtifact
            | RecoveryFailureClass::NonContiguousBranchTransitionTail
            | RecoveryFailureClass::UnsupportedLegacySemantics
            | RecoveryFailureClass::MissingAuthoritativeParentClosure
            | RecoveryFailureClass::ReplayFailure
            | RecoveryFailureClass::UnsupportedRetainedEntitySelectionReplay
            | RecoveryFailureClass::UnsupportedOwnedGraphSelectionReplay
            | RecoveryFailureClass::RequiredRecordFormat { .. }
            | RecoveryFailureClass::SchemaMismatch
            | RecoveryFailureClass::DeclaredSchemaMismatch
            | RecoveryFailureClass::ProfileMismatch
            | RecoveryFailureClass::RuntimeNameMismatch => ErrorOperation::Recover,
        };
        let mut context = ErrorContext::new(RelationalSubsystem::Durability, operation);
        context.suggested_fix = suggested_fix;
        Self {
            class,
            detail: detail.into(),
            history_drift_class: None,
            authority_continuity_mismatch: None,
            storage_unavailable: None,
            context,
        }
    }

    pub fn with_history_drift_class(mut self, drift_class: HistoryDriftClass) -> Self {
        self.history_drift_class = Some(drift_class);
        self
    }

    pub fn with_authority_continuity_mismatch(
        mut self,
        mismatch: RecoveryAuthorityContinuityMismatch,
    ) -> Self {
        self.detail = format!("{}: {}", self.detail, mismatch.summary());
        self.authority_continuity_mismatch = Some(mismatch);
        self
    }
}

impl From<crate::storage::data::storage_unavailable::RelationalStorageUnavailable>
    for DurabilityError
{
    fn from(
        failure: crate::storage::data::storage_unavailable::RelationalStorageUnavailable,
    ) -> Self {
        let mut error = Self::new(
            RecoveryFailureClass::ColdStorageUnavailable,
            format!("committed storage unavailable: {failure:?}"),
        );
        error.storage_unavailable = Some(failure);
        error
    }
}

/// Operations used by the Relational owners.
pub trait DurabilityErrorOwnerPort: Sized {
    fn corrupt_checkpoint(detail: impl Into<String>) -> Self;
}

impl DurabilityErrorOwnerPort for DurabilityError {
    fn corrupt_checkpoint(detail: impl Into<String>) -> Self {
        Self::new(RecoveryFailureClass::CorruptCheckpoint, detail)
    }
}
