//! Relational's durable medium, implemented over the home's two ordered
//! journals: canonical commits at their positions, branch transitions at
//! their sequences.
//!
//! Store never decodes an artifact. It persists the bytes at the artifact's
//! position or sequence under one durable root decision and reports the fate
//! in Relational's terms: durable, proven to have had no effect, or unknown.

use std::sync::Arc;
mod initial_inputs;
mod transition_publication;

use worth_relational::facade::durability::{
    DurablePublicationFate, RelationalBranchTransitionArtifact, RelationalCanonicalCommitArtifact,
    RelationalDurableMedium,
};
use worth_store::physical_runtime::{
    AdmittedRecordPlacementPolicy, OrderedJournal, OrderedJournalDenial, OrderedJournalPublication,
    OrderedJournalPublicationFailure, OrderedJournalPublished, PhysicalMutationDeadline,
    PhysicalMutationPreparationDeferred, PhysicalMutationPreparationDenial,
    PhysicalMutationPreparationRefusal, RecordAppendDenial, ServingPhysicalRuntime,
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
    /// Append `bytes` at `entry` of the borrowed journal.
    fn publish_entry(
        &self,
        journal: Result<OrderedJournal<'_>, OrderedJournalDenial>,
        entry: u64,
        bytes: &[u8],
    ) -> DurablePublicationFate<String> {
        let journal = match journal {
            Ok(journal) => journal,
            Err(denial) => {
                return DurablePublicationFate::ProvenNoEffect {
                    detail: format!("journal unavailable: {denial:?}"),
                };
            }
        };
        let Some(deadline) =
            PhysicalMutationDeadline::after_milliseconds(PUBLICATION_DEADLINE_MILLIS)
        else {
            return DurablePublicationFate::ProvenNoEffect {
                detail: "publication deadline is not representable".to_owned(),
            };
        };
        let publication =
            OrderedJournalPublication::new(entry, bytes.to_vec(), self.placement, deadline);
        match journal.publish_after_writer(publication) {
            Ok(
                OrderedJournalPublished::Committed(_)
                | OrderedJournalPublished::AlreadyCommitted(_),
            ) => DurablePublicationFate::Committed,
            Err(failure) => publication_failure(failure, bytes.len()),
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
                    detail: format!("{denial:?}"),
                })?;
        let bytes = journal
            .read(
                sequence.0,
                crate::recovered_transitions::MAXIMUM_TRANSITION_BYTES,
            )
            .map_err(|failure| Failure::Unavailable {
                detail: format!("{failure:?}"),
            })?;
        RelationalBranchTransitionArtifact::from_untrusted_bytes(bytes.into_bytes())
            .map_err(Failure::Frame)
    }

    fn publish(
        &self,
        artifact: &RelationalCanonicalCommitArtifact,
    ) -> DurablePublicationFate<String> {
        self.publish_entry(
            self.serving().canonical_commits(),
            artifact.position().0,
            artifact.as_bytes(),
        )
    }

    fn publish_transition(
        &self,
        artifact: &RelationalBranchTransitionArtifact,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> DurablePublicationFate<String> {
        self.publish_branch_transition(artifact, request)
    }
}

/// Every journal failure either happened before any effect or leaves the fate
/// to recovery; nothing in between is reported as durable.
fn publication_failure(
    failure: OrderedJournalPublicationFailure,
    payload_bytes: usize,
) -> DurablePublicationFate<String> {
    // The physical runtime renders a preparation refusal by name alone; the
    // refusal itself names the exceeded record, byte or slot limit, and the
    // payload size is the observed side of a byte limit.
    let detail = match &failure {
        OrderedJournalPublicationFailure::Preparation(
            refusal @ (PhysicalMutationPreparationRefusal::Denied(
                PhysicalMutationPreparationDenial::RecordAppend(
                    RecordAppendDenial::BatchByteLimitExceeded,
                ),
            )
            | PhysicalMutationPreparationRefusal::Deferred(
                PhysicalMutationPreparationDeferred::PreparedPayloadBytes { .. },
            )),
        ) => format!(
            "Preparation({refusal:?}): a {payload_bytes}-byte journal entry; a Home canonical commit admits at most {MAXIMUM_CANONICAL_COMMIT_BYTES} bytes"
        ),
        OrderedJournalPublicationFailure::Preparation(refusal) => {
            format!("Preparation({refusal:?})")
        }
        other => format!("{other:?}"),
    };
    match failure {
        OrderedJournalPublicationFailure::Indeterminate(_)
        | OrderedJournalPublicationFailure::CompletedWithoutRecord => {
            DurablePublicationFate::Indeterminate { detail }
        }
        OrderedJournalPublicationFailure::EmptyPayload
        | OrderedJournalPublicationFailure::PositionGap { .. }
        | OrderedJournalPublicationFailure::PositionConflict(_)
        | OrderedJournalPublicationFailure::AnchorTableFull
        | OrderedJournalPublicationFailure::Unresolved { .. }
        | OrderedJournalPublicationFailure::Batch(_)
        | OrderedJournalPublicationFailure::Idempotency(_)
        | OrderedJournalPublicationFailure::Preparation(_)
        | OrderedJournalPublicationFailure::ProvenNoEffect(_)
        | OrderedJournalPublicationFailure::Read(_) => {
            DurablePublicationFate::ProvenNoEffect { detail }
        }
        // A failure this build does not know cannot be proven harmless.
        _ => DurablePublicationFate::Indeterminate { detail },
    }
}
