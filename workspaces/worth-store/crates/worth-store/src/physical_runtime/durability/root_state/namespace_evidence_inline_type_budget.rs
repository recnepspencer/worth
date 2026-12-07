//! Unit-only layout evidence; constructs no runtime, proof or authority.
use super::*;

pub(crate) fn collect(census: &mut crate::inline_type_sizes::Census) {
    {
        let mut owner = census.owner::<PhysicalRootNamespaceDurabilityEvidence>("workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/root_state/namespace_evidence.rs", "PhysicalRootNamespaceDurabilityEvidence", 128 * 1024);
        owner.field::<PhysicalDurabilityGroupBasis>("Published.group");
        owner.field::<u64>("Published.source_generation");
        owner.field::<u64>("Published.current_generation");
        owner.field::<PhysicalEffectIdentity>("Published.replacement");
        owner.field::<PhysicalEffectIdentity>("Published.namespace_synchronization");
        owner.field::<crate::physical_runtime::PhysicalMutationIdentity>("Retirement.operation");
        owner.field::<u64>("Retirement.source_generation");
        owner.field::<u64>("Retirement.current_generation");
        owner.field::<PhysicalEffectIdentity>("Retirement.replacement");
        owner.field::<PhysicalEffectIdentity>("Retirement.namespace_synchronization");
        owner.field::<crate::physical_runtime::PhysicalMutationIdentity>(
            "ManifestResidue.operation",
        );
        owner.field::<worth_store_physical_format::PersistedRecordIdentity>(
            "ManifestResidue.manifest",
        );
        owner.field::<u64>("ManifestResidue.source_generation");
        owner.field::<u64>("ManifestResidue.current_generation");
        owner.field::<PhysicalEffectIdentity>("ManifestResidue.replacement");
        owner.field::<PhysicalEffectIdentity>("ManifestResidue.namespace_synchronization");
        #[cfg(feature = "certification-test-authority")]
        {
            owner.field::<crate::physical_runtime::PhysicalMutationIdentity>("TierEpoch.operation");
            owner.field::<u64>("TierEpoch.epoch");
            owner.field::<u64>("TierEpoch.source_generation");
            owner.field::<u64>("TierEpoch.current_generation");
            owner.field::<PhysicalEffectIdentity>("TierEpoch.replacement");
            owner.field::<PhysicalEffectIdentity>("TierEpoch.namespace_synchronization");
        }
    }
}
