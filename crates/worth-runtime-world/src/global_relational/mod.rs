//! One Native storage owner for the Home-wide truth.

mod read;
mod recovery;
mod write;

pub use read::{
    GlobalAuthorizationObservationDenial, GlobalAuthorizationSubject, GlobalRelationalRead,
};
pub use recovery::GlobalRelationalRecoveryDenial;
use std::sync::{Mutex, MutexGuard};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::HomeIdentity;
pub use worth_global_substrate::{
    ExpectedSubstrateRev, SubstrateDenial, SubstrateReadLoan, SubstrateSeq, SubstrateWritePosture,
};
use worth_relational::facade::{
    branch::{AdmittedRelationalBranchBasis, RelationalBranchBasisDenial},
    durability::{
        RelationalCheckpointArtifactPolicy, RelationalDurableMedium, RelationalNativeCheckpoint,
        RelationalNativeCheckpointCaptureDenial,
    },
    indexes::DerivedIndexDefinition,
    runtime::{
        RelationalRuntime, RelationalRuntimeConstructionDenial, RelationalRuntimeDefinition,
    },
};
pub use write::{GlobalRelationalCommit, GlobalRelationalDenial, GlobalRelationalWrite};

/// The application-wide relational runtime and its blob staging custody.
/// The Native root cell publishes independently of World history and Signal.
pub struct GlobalRelationalWorld {
    runtime: RelationalRuntime,
    home: HomeIdentity,
    blob_staging: blobs::BlobStaging,
    // The same guard selects the visibility loan, checks CAS, holds the
    // authorization observation current, and covers Native publication.
    publication: Mutex<()>,
}

impl GlobalRelationalWorld {
    pub fn memory(
        definition: RelationalRuntimeDefinition,
    ) -> Result<Self, RelationalRuntimeConstructionDenial> {
        definition.build().map(|runtime| {
            let id = u128::from(runtime.runtime_instance_id()) | (1 << 127);
            let home =
                HomeIdentity::from_observed_bytes(id.to_le_bytes()).expect("nonzero memory Home");
            Self::new(home, runtime)
        })
    }

    pub fn durable(
        home: HomeIdentity,
        definition: RelationalRuntimeDefinition,
        medium: Box<dyn RelationalDurableMedium>,
    ) -> Result<Self, RelationalRuntimeConstructionDenial> {
        definition
            .build_durable(medium)
            .map(|runtime| Self::new(home, runtime))
    }

    fn new(home: HomeIdentity, runtime: RelationalRuntime) -> Self {
        Self {
            runtime,
            home,
            blob_staging: blobs::BlobStaging::new(home),
            publication: Mutex::new(()),
        }
    }

    /// Open an exact, repeatable read of the current global truth.
    pub fn snapshot(&self) -> Result<GlobalRelationalRead<'_>, GlobalRelationalDenial> {
        let _publication = self.lock_publication()?;
        self.open_read()
    }

    pub fn capture_checkpoint(
        &self,
        request: &ExecutionRequest<'_, '_>,
        policy: RelationalCheckpointArtifactPolicy<'_>,
    ) -> Result<RelationalNativeCheckpoint, RelationalNativeCheckpointCaptureDenial> {
        self.runtime
            .durability_authority()
            .native_checkpoint_with_policy(request, request.allocation_policy(), policy)
    }

    /// Binds the declaration's Native index before the Home begins serving.
    /// Recovery must already hold the same definition at a nonempty frontier.
    pub fn install_index(
        &mut self,
        definition: DerivedIndexDefinition,
    ) -> Result<DerivedIndexDefinition, String> {
        if let Some(installed) = self
            .runtime
            .index_access()
            .definition_lookup_snapshot()
            .matching_definition(&definition)
        {
            return Ok(installed);
        }
        if self.current_revision().sequence() != SubstrateSeq::default() {
            return Err(format!(
                "recovered global index '{}' is missing",
                definition.name
            ));
        }
        self.runtime
            .index_authority()
            .register(definition)
            .map_err(|cause| format!("global index registration refused: {cause:?}"))
    }

    fn lock_publication(&self) -> Result<MutexGuard<'_, ()>, GlobalRelationalDenial> {
        self.publication
            .lock()
            .map_err(|_| GlobalRelationalDenial::OwnerInterrupted)
    }

    fn current_basis(&self) -> Result<AdmittedRelationalBranchBasis, RelationalBranchBasisDenial> {
        self.runtime
            .admit_branch_basis(&self.runtime.main_branch_identity())
    }

    fn current_revision(&self) -> ExpectedSubstrateRev {
        let position = self
            .runtime
            .history()
            .latest_patch_stream_position()
            .map_or(0, |position| position.0);
        ExpectedSubstrateRev::observed(self.home, SubstrateSeq::from_position(position))
    }
}

pub(crate) mod blobs;
