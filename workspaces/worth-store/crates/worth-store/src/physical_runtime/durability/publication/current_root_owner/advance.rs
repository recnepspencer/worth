//! Install the exact durable root and its co-committed pin.
use super::advance_validation::validate_advance;
use super::*;
use crate::physical_runtime::stability::durable_pins::SuccessorRootPin;

impl PhysicalCurrentRootOwner {
    pub(in crate::physical_runtime) fn advance(
        &self,
        durable: RootNamespaceDurablePhysicalMutationMembers,
        pin: Option<&SuccessorRootPin>,
    ) -> PhysicalCurrentRootAdvanceOutcome {
        let mut state = self.lock_publication_state();
        let mut reclaim = self.lock_reclaim();
        let reclaim_member = if let Some(fence) = reclaim.as_ref() {
            match durable.members() {
                [member]
                    if fence.expected_root == state.current_root.root_cell()
                        && fence.accepts(member.mutation_identity()) =>
                {
                    Some(member.mutation_identity())
                }
                _ => {
                    return PhysicalCurrentRootAdvanceOutcome::InspectionRequired(
                        IndeterminatePhysicalCurrentRootAdvance::new(
                            durable,
                            PhysicalCurrentRootAdvanceFailureCause::ReclaimFenceMismatch,
                        ),
                    );
                }
            }
        } else {
            None
        };
        let cause = validate_advance(&state.current_root, &durable).or_else(|| {
            (!state.committed_root_published())
                .then_some(PhysicalCurrentRootAdvanceFailureCause::CurrentRootMismatch)
        });
        if let Some(cause) = cause {
            return PhysicalCurrentRootAdvanceOutcome::InspectionRequired(
                IndeterminatePhysicalCurrentRootAdvance::new(durable, cause),
            );
        }
        if self.publication.settle_wal_publication(&durable).is_err() {
            return PhysicalCurrentRootAdvanceOutcome::InspectionRequired(
                IndeterminatePhysicalCurrentRootAdvance::new(
                    durable,
                    PhysicalCurrentRootAdvanceFailureCause::PublicationRetentionMismatch,
                ),
            );
        }
        if let Some(pin) = pin
            && pin
                .install(&self.read_protection, durable.successor_root())
                .is_err()
        {
            return PhysicalCurrentRootAdvanceOutcome::InspectionRequired(
                IndeterminatePhysicalCurrentRootAdvance::new(
                    durable,
                    PhysicalCurrentRootAdvanceFailureCause::SuccessorPinUnavailable,
                ),
            );
        }
        let namespace_evidence =
            crate::physical_runtime::durability::PhysicalRootNamespaceDurabilityEvidence::Published {
                group: durable.group_basis(),
                source_generation: durable.source_root_generation(),
                current_generation: durable.current_root_generation(),
                replacement: durable
                    .replacement_effect_identity()
                    .expect("a namespace-durable root has a replacement effect"),
                namespace_synchronization: durable
                    .namespace_effect_identity()
                    .expect("a namespace-durable root has a namespace synchronization effect"),
            };
        let (core, _replacement, _namespace_synchronization) = durable.into_parts();
        let group = core.group();
        let member_identities = core.members().to_vec().into_boxed_slice();
        let (mut candidate, members) = core.release_transition();
        candidate.commit_arena_reservations();
        let (
            source_root,
            successor_free_space,
            current_root,
            current_artifacts,
            root_planning_observation,
        ) = candidate.into_root_parts();
        let retained_root = RetainedPhysicalRoot::from_manifest(source_root.clone());
        let published = state.publish_replacing_successor(
            &source_root,
            current_root.clone(),
            successor_free_space,
            namespace_evidence,
        );
        assert!(
            published.is_ok(),
            "a validated root advance materializes over the root on media"
        );
        if let (Some(fence), Some(mutation)) = (reclaim.as_mut(), reclaim_member) {
            fence.advance(mutation, current_root.root_cell());
        }
        PhysicalCurrentRootAdvanceOutcome::Advanced(CompletedPhysicalRootPublication {
            group,
            member_identities,
            members,
            roots: vec![CompletedPublicationRoots {
                current_root,
                retained_root,
            }],
            current_artifacts,
            root_planning_observation,
        })
    }
}
