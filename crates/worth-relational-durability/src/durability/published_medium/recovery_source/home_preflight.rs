//! Closed Home transport is preflighted before descriptor/incarnation publication.
use super::*;
use crate::durability::source_initial_inputs::{
    source_admission, RelationalInitialInputsRefusal as Refusal,
};
use std::sync::Arc;
use worth_execution::{ExecutionArray, ExecutionImmutableBytes, ExecutionRequest};
use worth_relational_storage::internal_port as storage;

impl RelationalDurableRecoverySource {
    /// Reattempt against the same immutable bytes/issuer after a denied request.
    /// Only the two concrete transport Vec backings are copied; bytes and
    /// validated original DATA retain their SAME intrinsic owners.
    pub fn copy_home_input_for_request(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, Refusal> {
        if self.readmitted_originals.is_none() {
            return Err(Refusal::Missing);
        }
        self.copy_original_transport_for_request(request)
    }
    /// Copy descriptive transport backing under its invoking request. This
    /// preserves the weaker ordinary source contract and creates no admission.
    pub(crate) fn copy_original_transport_for_request(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, Refusal> {
        let canonical_bytes =
            std::alloc::Layout::array::<RelationalCanonicalCommitArtifact>(self.tail.len())
                .map_err(|_| Refusal::Malformed)?
                .size() as u64;
        let transition_bytes =
            std::alloc::Layout::array::<RelationalBranchTransitionArtifact>(self.transitions.len())
                .map_err(|_| Refusal::Malformed)?
                .size() as u64;
        let memory = request
            .reserve_retained_memory(
                canonical_bytes
                    .checked_add(transition_bytes)
                    .ok_or(Refusal::Malformed)?,
            )
            .map_err(|cause| Refusal::Request(cause.into()))?;
        let mut input = Self::new(
            self.checkpoint.clone(),
            self.tail.clone(),
            self.transitions.clone(),
            self.cold_source.clone(),
        );
        input.initial_inputs = self.initial_inputs.clone();
        input.readmitted_originals = self.readmitted_originals.clone();
        input.preflighted_checkpoint = self.preflighted_checkpoint.clone();
        input.source_memory = memory;
        Ok(input)
    }
    /// Closed Store source preparation transports bytes from its SAME retained
    /// Home read. This creates no runtime, schema authority or serving permission.
    pub fn from_home_original_bytes(
        checkpoint: Option<RelationalDurableCheckpointSource>,
        initial: Option<ExecutionImmutableBytes>,
        canonical: ExecutionArray<ExecutionImmutableBytes>,
        transitions: ExecutionArray<ExecutionImmutableBytes>,
        bounds: storage::durability::medium::read_protection::RelationalDurableReadBounds,
        source: Arc<dyn storage::durability::medium::cold_source::RelationalDurableColdSource>,
        world_selection: Option<
            Arc<crate::durability::home_world_catalog::RelationalWorldSourceCatalog>,
        >,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, Refusal> {
        let covered = checkpoint.as_ref().map_or(0, |source| source.covered().0);
        let through = checkpoint
            .as_ref()
            .map_or(0, |source| source.covered_transitions().0);
        if checkpoint.is_some() != bounds.selected_checkpoint
            || covered.checked_add(canonical.len() as u64) != Some(bounds.canonical.0)
            || through.checked_add(transitions.len() as u64) != Some(bounds.transitions.0)
        {
            return Err(Refusal::Malformed);
        }
        let memory = request
            .reserve_retained_memory(
                std::alloc::Layout::array::<RelationalCanonicalCommitArtifact>(canonical.len())
                    .map_err(|_| Refusal::Malformed)?
                    .size() as u64
                    + std::alloc::Layout::array::<RelationalBranchTransitionArtifact>(
                        transitions.len(),
                    )
                    .map_err(|_| Refusal::Malformed)?
                    .size() as u64,
            )
            .map_err(|cause| Refusal::Request(cause.into()))?;
        let mut tail = Vec::with_capacity(canonical.len());
        let mut branch = Vec::with_capacity(transitions.len());
        for bytes in canonical.iter() {
            request
                .consult()
                .map_err(|cause| Refusal::Request(cause.into()))?;
            tail.push(
                RelationalCanonicalCommitArtifact::from_owned_bytes(bytes.clone()).map_err(
                    |cause| {
                        Refusal::Source(
                            storage::durability::medium::read_protection::refusal::RelationalDurableOwnedReadRefusal::CanonicalFrame(cause),
                        )
                    },
                )?,
            );
        }
        for bytes in transitions.iter() {
            request
                .consult()
                .map_err(|cause| Refusal::Request(cause.into()))?;
            branch.push(
                RelationalBranchTransitionArtifact::from_owned_bytes(bytes.clone()).map_err(
                    |cause| {
                        Refusal::Source(
                            storage::durability::medium::read_protection::refusal::RelationalDurableOwnedReadRefusal::TransitionFrame(cause),
                        )
                    },
                )?,
            );
        }
        let mut input = Self::new(checkpoint, tail, branch, source);
        input.initial_inputs = initial;
        input.source_memory = memory;
        input.preflight_home(world_selection, request)?;
        if input.readmitted_originals.as_ref().is_some_and(|original| original.current.entries.iter().any(|entry| match entry {
            crate::durability::source_initial_inputs::image::InitialInputEntry::Birth(_) => false,
            crate::durability::source_initial_inputs::image::InitialInputEntry::Installation { follows_transition, .. } => *follows_transition > bounds.transitions,
        })) { return Err(Refusal::Malformed); }
        Ok(input)
    }

    fn preflight_home(
        &mut self,
        world_selection: Option<
            Arc<crate::durability::home_world_catalog::RelationalWorldSourceCatalog>,
        >,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), Refusal> {
        let complete = self
            .checkpoint
            .as_ref()
            .map(|source| source.complete_artifact().ok_or(Refusal::Missing))
            .transpose()?;
        let checkpoint = self
            .checkpoint
            .as_ref()
            .map(|source| {
                let image = source.admission_image().cloned().ok_or(Refusal::Native(
                    worth_relational_contracts::internal_port::durability::data::recovery_stop::RelationalRecoveryStop::AdmissionImage(
                        worth_relational_contracts::internal_port::durability::checkpoint_admission::refusal::RelationalCheckpointAdmissionRefusal::MissingArtifact,
                    ),
                ))?;
                let digest = *image.cut().checkpoint_digest();
                let checkpoint = crate::durability::log::native_checkpoint_codec::decode_checkpoint_with_image(
                    request, source.checkpoint().bytes(), self.cold_source.clone(), image,
                ).map_err(Refusal::Native)?.checkpoint;
                if crate::durability::checkpoint_coverage::checkpoint_coverage(&checkpoint) != source.covered()
                    || checkpoint.coverage.up_to_branch_transition != source.covered_transitions()
                {
                    return Err(Refusal::Malformed);
                }
                Ok(crate::durability::medium_recovery_readmission::PreflightedCheckpoint::new(digest, checkpoint))
            })
            .transpose()?;
        let initial = self
            .initial_inputs
            .as_ref()
            .ok_or(Refusal::Missing)?
            .clone();
        self.readmitted_originals = Some(Arc::new(source_admission::readmit(
            initial,
            complete,
            checkpoint.as_ref().map(|readmitted| &readmitted.checkpoint),
            world_selection,
            request,
        )?));
        self.preflighted_checkpoint =
            checkpoint.map(|cp| Arc::new(std::sync::Mutex::new(Some(cp))));
        Ok(())
    }
}
