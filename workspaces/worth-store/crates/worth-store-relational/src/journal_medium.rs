//! Relational's durable medium, implemented over the home's two ordered
//! journals: canonical commits at their positions, branch transitions at
//! their sequences.
//!
//! Store never decodes an artifact. It persists the bytes at the artifact's
//! position or sequence under one durable root decision and reports the fate
//! in Relational's terms: durable, proven to have had no effect, or unknown.

use std::sync::Arc;
mod initial_inputs;
mod publication_failure;
mod transition_publication;

use worth_relational::facade::durability::{
    DurablePublicationFate, RelationalBranchTransitionArtifact, RelationalCanonicalCommitArtifact,
    RelationalDurableMedium, RelationalDurableMediumFailure, RelationalDurableMediumStop,
};
use worth_store::physical_runtime::{
    AdmittedRecordPlacementPolicy, OrderedJournalName, OrderedJournalPublication,
    PhysicalMutationDeadline, ServingPhysicalRuntime,
};

/// How long one journal publication may take before Store refuses it.
const PUBLICATION_DEADLINE_MILLIS: u64 = 30_000;

pub(crate) struct StoreJournalMedium {
    world_selection: Option<
        Arc<
            worth_proof::VerifiedHomeWorldSelection<
                Arc<worth_relational::facade::durability::RelationalWorldSourceCatalog>,
            >,
        >,
    >,
    transition: Option<worth_proof::HomeProgramTransitionAuthority>,
    transition_required: Option<worth_proof::HomeProgramTransitionRequired>,
    serving: Option<Arc<ServingPhysicalRuntime>>,
    #[cfg(debug_assertions)]
    physical_owner_label: Option<Arc<()>>,
    placement: AdmittedRecordPlacementPolicy,
    cold_source: Option<Arc<crate::cold_source::StoreColdSource>>,
    checkpoint_selection: Arc<dyn crate::section::RelationalCheckpointSelectionSource>,
}

/// The largest append batch a Home's Relational journal publishes, and so the
/// largest canonical commit one transaction can make durable. Half of the
/// Home's 64 MiB WAL segment, the share anchored records already reserve, so
/// one commit's redo always fits a segment beside its group.
pub const MAXIMUM_CANONICAL_COMMIT_BYTES: u32 = 32 << 20;

impl StoreJournalMedium {
    pub(crate) fn new(
        serving: Arc<ServingPhysicalRuntime>,
        placement: AdmittedRecordPlacementPolicy,
        cold_source: Arc<crate::cold_source::StoreColdSource>,
        checkpoint_selection: Arc<dyn crate::section::RelationalCheckpointSelectionSource>,
    ) -> Self {
        Self {
            world_selection: None,
            transition: None,
            transition_required: None,
            #[cfg(debug_assertions)]
            physical_owner_label: Some(crate::physical_owner_labels::register::<Self>(&serving)),
            serving: Some(serving),
            placement,
            cold_source: Some(cold_source),
            checkpoint_selection,
        }
    }

    pub(crate) fn with_home_transition_authority(
        mut self,
        transition: Option<worth_proof::HomeProgramTransitionAuthority>,
        required: Option<worth_proof::HomeProgramTransitionRequired>,
    ) -> Self {
        self.transition = transition;
        self.transition_required = required;
        self
    }

    pub(crate) fn with_home_world_selection(
        mut self,
        selection: Option<
            Arc<
                worth_proof::VerifiedHomeWorldSelection<
                    Arc<worth_relational::facade::durability::RelationalWorldSourceCatalog>,
                >,
            >,
        >,
    ) -> Self {
        self.world_selection = selection;
        self
    }
    fn serving(&self) -> &Arc<ServingPhysicalRuntime> {
        self.serving
            .as_ref()
            .expect("retired medium cannot publish or read")
    }
}

impl StoreJournalMedium {
    /// A canonical commit leads the Home's next WAL member: entries other
    /// owners staged ride ahead of it and a registered follower's entries
    /// (the World occurrence it settles) behind it. Relational's fate is this
    /// member's real outcome for its own entry.
    fn publish_led_commit(
        &self,
        artifact: &RelationalCanonicalCommitArtifact,
    ) -> DurablePublicationFate<RelationalDurableMediumFailure> {
        if let Err(denial) = self.serving().canonical_commits() {
            return publication_failure::unavailable(denial);
        }
        let Some(deadline) =
            PhysicalMutationDeadline::after_milliseconds(PUBLICATION_DEADLINE_MILLIS)
        else {
            return publication_failure::no_effect(RelationalDurableMediumStop::DeadlineElapsed);
        };
        let bytes = artifact.as_bytes();
        let publication = OrderedJournalPublication::new(
            artifact.position().0,
            bytes.to_vec(),
            self.placement,
            deadline,
        );
        match self.serving().publish_led(
            OrderedJournalName::relational_canonical_commits(),
            publication,
            (
                artifact.commit_id().0,
                *artifact.payload_digest().as_bytes(),
            ),
            None,
        ) {
            Ok(_) => DurablePublicationFate::Committed,
            Err(failure) => publication_failure::bundle(failure),
        }
    }
}

impl std::fmt::Debug for StoreJournalMedium {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StoreJournalMedium")
            .finish_non_exhaustive()
    }
}

mod home_retirement;
impl RelationalDurableMedium for StoreJournalMedium {
    fn home_world_selection(
        &self,
    ) -> Option<
        Arc<
            worth_proof::VerifiedHomeWorldSelection<
                Arc<worth_relational::facade::durability::RelationalWorldSourceCatalog>,
            >,
        >,
    > {
        self.world_selection.clone()
    }

    fn home_transition_authority(&self) -> Option<&worth_proof::HomeProgramTransitionAuthority> {
        self.transition.as_ref()
    }
    fn home_transition_required(&self) -> Option<&worth_proof::HomeProgramTransitionRequired> {
        self.transition_required.as_ref()
    }
    fn publish_initial_inputs(
        &self,
        artifact: &worth_relational::facade::durability::RelationalSourceInitialInputsArtifact,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> DurablePublicationFate<
        worth_relational::facade::durability::RelationalInitialInputsPublicationDetail,
    > {
        self.publish_original_initial_inputs(artifact, request)
    }
    fn preflight_source_retirement(
        &self,
        source: &dyn worth_relational::facade::durability::RelationalDurableColdSource,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), worth_relational::facade::durability::RelationalMediumRetirementDenial> {
        self.preflight_home_retirement(source, request)
    }
    fn advance_source_retirement(
        &mut self,
        source: &dyn worth_relational::facade::durability::RelationalDurableColdSource,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<
        worth_relational::facade::durability::RelationalMediumRetirementProgress,
        worth_relational::facade::durability::RelationalMediumRetirementDenial,
    > {
        self.advance_home_retirement(source, request)
    }

    fn checkpoint_selection(
        &self,
        subject: &worth_relational::facade::durability::OpaqueCapturedCheckpointSubject,
    ) -> worth_relational::facade::durability::CheckpointSelectionObservation {
        crate::section::selection::observe(self.checkpoint_selection.as_ref(), subject)
    }
    fn cold_source(
        &self,
    ) -> Arc<dyn worth_relational::facade::durability::RelationalDurableColdSource> {
        self.cold_source
            .as_ref()
            .expect("serving medium owns its source")
            .clone()
    }
    fn read_transition(
        &self,
        sequence: worth_relational::facade::branch::RelationalBranchTransitionSequence,
    ) -> Result<
        RelationalBranchTransitionArtifact,
        worth_relational::facade::durability::RelationalDurableTransitionReadFailure,
    > {
        use worth_relational::facade::durability::RelationalDurableTransitionReadFailure as Failure;
        let journal =
            self.serving()
                .branch_transitions()
                .map_err(|denial| Failure::Unavailable {
                    detail: denial.to_string(),
                })?;
        let bytes = journal
            .read(
                sequence.0,
                crate::recovered_transitions::MAXIMUM_TRANSITION_BYTES,
            )
            .map_err(|failure| Failure::Unavailable {
                detail: failure.to_string(),
            })?;
        RelationalBranchTransitionArtifact::from_untrusted_bytes(bytes.into_bytes())
            .map_err(Failure::Frame)
    }

    fn publish(
        &self,
        artifact: &RelationalCanonicalCommitArtifact,
    ) -> DurablePublicationFate<RelationalDurableMediumFailure> {
        self.publish_led_commit(artifact)
    }

    fn publish_transition(
        &self,
        artifact: &RelationalBranchTransitionArtifact,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> DurablePublicationFate<RelationalDurableMediumFailure> {
        self.publish_branch_transition(artifact, request)
    }
}
