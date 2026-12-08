use super::super::RecordPublicationDirector;
use crate::physical_runtime::{
    PhysicalCurrentRootAdvanceOutcome, PhysicalRootNamespaceDurabilityOutcome,
    PhysicalRootReplacementOutcome, RootNamespaceDurablePhysicalMutationMembers,
    RootPublicationPreparedPhysicalMutationMembers, RootReplacedPhysicalMutationMembers,
};

impl RecordPublicationDirector {
    pub(in super::super) fn replace_prepared_root(
        &self,
        prepared: RootPublicationPreparedPhysicalMutationMembers,
    ) -> PhysicalRootReplacementOutcome {
        let Some(runtime) = self.roots.runtime.upgrade() else {
            return PhysicalRootReplacementOutcome::runtime_released(prepared);
        };
        crate::physical_runtime::durability::replace_root_candidate(
            prepared,
            &self.roots.root_work,
            &runtime.health,
        )
    }

    pub(in super::super) fn synchronize_replaced_root_namespace(
        &self,
        replaced: RootReplacedPhysicalMutationMembers,
    ) -> PhysicalRootNamespaceDurabilityOutcome {
        let Some(runtime) = self.roots.runtime.upgrade() else {
            return PhysicalRootNamespaceDurabilityOutcome::runtime_released(replaced);
        };
        crate::physical_runtime::durability::synchronize_root_namespace(
            replaced,
            &self.roots.root_work,
            &runtime.health,
        )
    }

    pub(in super::super) fn advance_namespace_durable_root(
        &self,
        durable: RootNamespaceDurablePhysicalMutationMembers,
    ) -> PhysicalCurrentRootAdvanceOutcome {
        self.advance_namespace_durable_root_with_pin(durable, None)
    }

    pub(in super::super) fn advance_namespace_durable_root_with_pin(
        &self,
        durable: RootNamespaceDurablePhysicalMutationMembers,
        pin: Option<&crate::physical_runtime::stability::durable_pins::SuccessorRootPin>,
    ) -> PhysicalCurrentRootAdvanceOutcome {
        let outcome = self.roots.root_owner.advance(durable, pin);
        if let PhysicalCurrentRootAdvanceOutcome::Advanced(completed) = &outcome {
            // Only this group's completed data becomes live payload. Another
            // manually driven group may still hold candidate growth leases.
            self.roots
                .root_owner
                .settle_completed_candidate_growth(completed.settled_members());
            self.compaction.note_superseded_inline_generation(
                completed.retained_root().manifest(),
                completed.current_root(),
            );
            for member in completed.settled_members() {
                if let Some(copy) = member.source_copy_evidence()
                    && self
                        .observe_published_extent_copy(
                            copy.operation(),
                            completed.current_root().generation(),
                            copy.publication_lsn(),
                        )
                        .is_err()
                {
                    // The root is already durably published. Preserve that
                    // fact while revoking further work; the copy obligation
                    // remains held for inspection rather than disappearing.
                    if let Some(runtime) = self.roots.runtime.upgrade() {
                        runtime.health.revoke();
                    }
                }
            }
        }
        if matches!(
            outcome,
            PhysicalCurrentRootAdvanceOutcome::InspectionRequired(_)
        ) && let Some(runtime) = self.roots.runtime.upgrade()
        {
            runtime.health.revoke();
        }
        outcome
    }
}
