//! Reopen with Relational recovering from a filed checkpoint, under the World
//! selection the World journal (and an optional World image) describes, as a
//! Directory Home reopens after it checkpoints.
use super::*;
use std::sync::Arc;
use worth_proof::{HomeIncarnationFence, HomeWorldSelectionOwner, VerifiedHomeWorldSelection};
use worth_relational::facade::branch::RelationalBranchTransitionSequence;
use worth_relational::facade::durability::{
    CompleteRelationalNativeCheckpoint, DurablePublicationFate, RelationalBranchTransitionArtifact,
    RelationalCanonicalCommitArtifact, RelationalDurableColdSource, RelationalDurableMedium,
    RelationalDurableMediumFailure, RelationalDurableTransitionReadFailure,
    RelationalWorldSourceCatalog,
};

/// The Home's medium, with the World selection Relational recovery keeps.
#[derive(Debug)]
struct SelectionMedium {
    inner: Box<dyn RelationalDurableMedium>,
    selection: Arc<VerifiedHomeWorldSelection<Arc<RelationalWorldSourceCatalog>>>,
}

impl RelationalDurableMedium for SelectionMedium {
    fn home_world_selection(
        &self,
    ) -> Option<Arc<VerifiedHomeWorldSelection<Arc<RelationalWorldSourceCatalog>>>> {
        Some(self.selection.clone())
    }
    fn checkpoint_selection(
        &self,
        subject: &worth_relational::facade::durability::OpaqueCapturedCheckpointSubject,
    ) -> worth_relational::facade::durability::CheckpointSelectionObservation {
        self.inner.checkpoint_selection(subject)
    }
    fn cold_source(&self) -> Arc<dyn RelationalDurableColdSource> {
        self.inner.cold_source()
    }
    fn read_transition(
        &self,
        sequence: RelationalBranchTransitionSequence,
    ) -> Result<RelationalBranchTransitionArtifact, RelationalDurableTransitionReadFailure> {
        self.inner.read_transition(sequence)
    }
    fn publish(
        &self,
        artifact: &RelationalCanonicalCommitArtifact,
    ) -> DurablePublicationFate<RelationalDurableMediumFailure> {
        self.inner.publish(artifact)
    }
    fn publish_transition(
        &self,
        artifact: &RelationalBranchTransitionArtifact,
        request: &ExecutionRequest<'_, '_>,
    ) -> DurablePublicationFate<RelationalDurableMediumFailure> {
        self.inner.publish_transition(artifact, request)
    }
}

impl Fixture {
    /// File a Relational checkpoint of the current runtime on the Home medium.
    pub(in super::super) fn file_relational_checkpoint(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> CompleteRelationalNativeCheckpoint {
        let capture = worth_testkit_relational::initial_input_source::capture_external(
            &self.native,
            &self.native_medium,
            request,
        );
        self.native_medium
            .file_checkpoint(capture.checkpoint().clone());
        capture
    }

    pub(in super::super) fn reopen_checkpointed(
        self,
        request: &ExecutionRequest<'_, '_>,
        checkpoint: Option<&CompleteRelationalNativeCheckpoint>,
        image: Option<worth_execution::ExecutionImmutableBytes>,
    ) -> Result<Self, WorldReadmissionDenial> {
        let Self {
            clock: _,
            native_medium,
            recorder,
            world,
            native,
            owners,
            signal_medium,
        } = self;
        let bridge = matches!(owners, SignalOwners::Bridge(_));
        drop(world);
        drop((native, owners));
        let recorder = recorder.successor();
        let signal_medium = signal_medium.successor(request);
        let kind = if bridge {
            OwnerKind::Bridge
        } else {
            OwnerKind::Plain(signal_medium::readmit(signal_medium.clone(), request))
        };
        let source = match &image {
            Some(image) => recorder.data_snapshot(Some(image.clone()), |_| {}),
            None => recorder.snapshot(),
        };
        let catalog =
            PreparedWorldHomeData::from_home_source(recorder.binding().clone(), source, request)?
                .native_selection()
                .expect("a bootstrapped World names its sources");
        let owner = HomeWorldSelectionOwner::from_retained_home_owner(
            [0x5A; 16],
            HomeIncarnationFence::from_owner(
                recorder.binding().incarnation().get().try_into().unwrap(),
            ),
            Arc::new(()),
        );
        let authority = owner.authority();
        let (admitted, completion) = owner.admit_source(catalog);
        let selection = Arc::new(authority.verify_source(admitted).unwrap());
        let mut native = worth_relational::facade::runtime::RelationalRuntimeApi::builder()
            .profile(worth_relational::facade::config::RelationalRuntimeProfile::CertificationCore)
            .schema_registry(worth_testkit_relational::durable_publication::schema())
            .build_durable(Box::new(SelectionMedium {
                inner: native_medium.attachment(),
                selection,
            }))
            .unwrap();
        native
            .prepare_initial_schema_installation()
            .unwrap()
            .install(worth_testkit_relational::initial_input_source::additions())
            .unwrap();
        let input = match checkpoint {
            Some(checkpoint) => worth_testkit_relational::initial_input_source::home_image_input(
                &native_medium,
                checkpoint,
                request,
            ),
            None => worth_testkit_relational::initial_input_source::journal_home_input(
                &native_medium,
                request,
            ),
        }
        .unwrap();
        let plan = native
            .durability()
            .recovery_plan_from_source(
                request,
                input,
                RecoveryVerificationMode::NormalRecoveryVerification,
            )
            .unwrap();
        let (_, authority) = native
            .durability_recovery()
            .recover_with_authority(request, plan)
            .unwrap();
        drop(completion);
        Self::attach(
            native,
            native_medium,
            recorder,
            request,
            Admission::Recovered(authority, image),
            kind,
            signal_medium,
            RuntimeWorldBudgets::without_policy_limits(),
            None,
        )
    }
}
