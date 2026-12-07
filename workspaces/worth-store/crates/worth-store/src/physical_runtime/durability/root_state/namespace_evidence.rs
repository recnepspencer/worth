//! The evidence that a root's namespace synchronization completed.
//!
//! Each live publication path records which effect replaced the bootstrap
//! catalog and which synchronized the parent namespace, and the source and
//! current generations they made durable. A successor root materializes only
//! against this evidence.

use crate::physical_runtime::{PhysicalDurabilityGroupBasis, PhysicalEffectIdentity};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) enum PhysicalRootNamespaceDurabilityEvidence {
    Published {
        group: PhysicalDurabilityGroupBasis,
        source_generation: u64,
        current_generation: u64,
        replacement: PhysicalEffectIdentity,
        namespace_synchronization: PhysicalEffectIdentity,
    },
    Retirement {
        operation: crate::physical_runtime::PhysicalMutationIdentity,
        source_generation: u64,
        current_generation: u64,
        replacement: PhysicalEffectIdentity,
        namespace_synchronization: PhysicalEffectIdentity,
    },
    ManifestResidue {
        operation: crate::physical_runtime::PhysicalMutationIdentity,
        manifest: worth_store_physical_format::PersistedRecordIdentity,
        source_generation: u64,
        current_generation: u64,
        replacement: PhysicalEffectIdentity,
        namespace_synchronization: PhysicalEffectIdentity,
    },
    #[cfg(feature = "certification-test-authority")]
    TierEpoch {
        operation: crate::physical_runtime::PhysicalMutationIdentity,
        epoch: u64,
        source_generation: u64,
        current_generation: u64,
        replacement: PhysicalEffectIdentity,
        namespace_synchronization: PhysicalEffectIdentity,
    },
}

/// The retained source and the current generation one namespace
/// synchronization made durable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) struct SynchronizedRootLineage {
    pub(in crate::physical_runtime) source_generation: u64,
    pub(in crate::physical_runtime) current_generation: u64,
}

impl PhysicalRootNamespaceDurabilityEvidence {
    /// The lineage this publication synchronized.
    pub(in crate::physical_runtime) const fn synchronized_lineage(
        &self,
    ) -> SynchronizedRootLineage {
        match *self {
            Self::Published {
                source_generation,
                current_generation,
                ..
            }
            | Self::Retirement {
                source_generation,
                current_generation,
                ..
            }
            | Self::ManifestResidue {
                source_generation,
                current_generation,
                ..
            } => SynchronizedRootLineage {
                source_generation,
                current_generation,
            },
            #[cfg(feature = "certification-test-authority")]
            Self::TierEpoch {
                source_generation,
                current_generation,
                ..
            } => SynchronizedRootLineage {
                source_generation,
                current_generation,
            },
        }
    }
}
#[cfg(test)]
#[path = "namespace_evidence_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;
