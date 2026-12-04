use crate::transactions::data::{TransactionId, WorkerIntentBatch};
use worth_relational_mutation::internal_port::mvcc::transaction::intent::RelationalTransactionIntentOwnerPort as _;

use super::{
    DetachedRelationalTransactionOverlay, RelationalTransactionFootprint,
    RelationalTransactionIntent,
};
mod backing;
mod replay_staging;
mod selection_preparation;

/// Move-only detached transaction bound to one owner-admitted exact basis.
/// It contains no reference to `RelationalRuntime`.
#[derive(Debug)]
pub struct BranchBoundRelationalTransaction(Box<dyn backing::BoundTransactionBacking>);

impl BranchBoundRelationalTransaction {
    pub(super) fn from_state(state: BranchBoundTransactionState) -> Self {
        Self(Box::new(state))
    }

    pub(in crate::mvcc) fn into_state(self) -> BranchBoundTransactionState {
        self.0.into_state()
    }
}

impl std::ops::Deref for BranchBoundRelationalTransaction {
    type Target = BranchBoundTransactionState;

    fn deref(&self) -> &Self::Target {
        self.0.state()
    }
}

impl std::ops::DerefMut for BranchBoundRelationalTransaction {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.0.state_mut()
    }
}

#[doc(hidden)]
#[derive(Debug)]
pub struct BranchBoundTransactionState {
    pub(crate) appendix_adoption:
        Option<std::sync::Arc<crate::history::data::CanonicalRequiredOutputOrigin>>,
    pub(crate) prepared_coupled_commands:
        std::sync::Mutex<Option<std::sync::Arc<super::OwnedNormalizedPlan>>>,
    pub(crate) authored_coupling: Option<std::sync::Arc<crate::mvcc::BoundAuthoredCoupling>>,
    pub(crate) content: crate::content::RelationalContentAttachments,
    pub(crate) symbols: crate::runtime::RuntimeSymbolTable,
    /// Point-read custody per record: the region's Head lease, or one
    /// charged slot of a region whose whole Head cannot fit its pool.
    pub(crate) read_leases: std::collections::BTreeMap<
        (
            crate::identity::data::PartitionId,
            crate::storage::residency::RegionRecordLocus,
        ),
        crate::storage::residency::RegionRecordLease,
    >,
    pub(crate) basis: crate::branch::AdmittedRelationalBranchBasis,
    pub(crate) mutation_authority: crate::branch::RelationalBranchMutationAuthority,
    pub(crate) transaction_id: TransactionId,
    pub(crate) intent: RelationalTransactionIntent,
    pub(crate) recovered_codec_publication_custody:
        Option<std::sync::Arc<crate::durability::RecoveredCodecPublicationCustody>>,
    pub(crate) schema_authority_input: Option<crate::schema::SchemaContinuityAuthorityInput>,
    pub(crate) home_target:
        Option<std::sync::Arc<crate::runtime::AdmittedRelationalHomeProgramTarget>>,
    pub(crate) home_step: Option<std::sync::Arc<crate::runtime::AdmittedRelationalHomeProgramStep>>,
    pub(crate) home_target_coverage:
        Option<std::sync::Arc<crate::runtime::RelationalHomeTargetCoverage>>,
    pub(crate) schema_origin: TransactionSchemaOrigin,
    pub(crate) schema_authority: std::sync::Arc<crate::branch::RelationalBranchRootSchemaAuthority>,
    pub(crate) overlay: DetachedRelationalTransactionOverlay,
    pub(crate) has_direct_reads: bool,
    pub(crate) maximum_savepoints: usize,
    pub(crate) footprint: RelationalTransactionFootprint,
    pub(crate) savepoints: Vec<super::RelationalTransactionSavepoint>,
    pub(crate) next_savepoint_ordinal: u64,
    pub(crate) last_merged_plan: Option<super::OwnedNormalizedPlan>,
    pub(crate) pending_symbols: Option<crate::runtime::PendingSymbolMeanings>,
    pub(crate) client_key_symbol_policy: crate::symbols::data::ClientKeySymbolPolicy,
    pub(crate) retention:
        std::sync::Arc<crate::history::retention::RelationalTransactionRetentionObligation>,
    pub(crate) control: crate::mvcc::RelationalOperationControl,
    pub(crate) naming_plan: Option<std::sync::Arc<crate::lineage::data::CommitNamingPlan>>,
    /// Tail replay's recorded output publication; never set by a live caller.
    pub(crate) recorded_output_publication:
        Option<std::sync::Arc<crate::durability::RecordedOutputPublication>>,
}

/// Where `schema_authority` came from. Only recovery replay of a recorded
/// schema-changing commit replaces the basis root's schema with its result.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TransactionSchemaOrigin {
    BasisRoot,
    RecordedReplayResult,
}

impl BranchBoundRelationalTransaction {
    /// The recorded result schema this replayed commit is judged under.
    pub(crate) fn recorded_result_schema(
        &self,
    ) -> Option<&std::sync::Arc<crate::branch::RelationalBranchRootSchemaAuthority>> {
        (self.schema_origin == TransactionSchemaOrigin::RecordedReplayResult)
            .then_some(&self.schema_authority)
    }

    pub(crate) fn mutation_schema_authority(
        &self,
    ) -> &std::sync::Arc<crate::branch::RelationalBranchRootSchemaAuthority> {
        Self::select_mutation_schema(&self.home_target, &self.schema_authority)
    }

    pub(crate) fn select_mutation_schema<'a>(
        home_target: &'a Option<
            std::sync::Arc<crate::runtime::AdmittedRelationalHomeProgramTarget>,
        >,
        schema_authority: &'a std::sync::Arc<crate::branch::RelationalBranchRootSchemaAuthority>,
    ) -> &'a std::sync::Arc<crate::branch::RelationalBranchRootSchemaAuthority> {
        home_target
            .as_ref()
            .map_or(schema_authority, |target| &target.meaning.schema)
    }

    pub fn transaction_id(&self) -> TransactionId {
        self.transaction_id
    }

    pub fn basis(&self) -> &crate::branch::AdmittedRelationalBranchBasis {
        &self.basis
    }

    pub fn footprint(&self) -> &RelationalTransactionFootprint {
        &self.footprint
    }

    /// Explicit deletion and retargeting of existing relations, before validation.
    pub fn staged_relation_endpoint_changes(
        &self,
    ) -> impl Iterator<
        Item = (
            crate::identity::data::RelationId,
            Option<[&crate::transactions::data::EntityReference; 2]>,
        ),
    > + '_ {
        use crate::transactions::data::{MutationIntent, RelationMutationIntent};
        self.overlay
            .batches()
            .iter()
            .flat_map(|batch| &batch.intents)
            .filter_map(|intent| match intent {
                MutationIntent::Relation(RelationMutationIntent::Delete(delete)) => {
                    Some((delete.relation_id, None))
                }
                MutationIntent::Relation(RelationMutationIntent::UpdateEndpoints(update)) => {
                    Some((update.relation_id, Some([&update.source, &update.target])))
                }
                _ => None,
            })
    }

    /// Attaches a commit-time persistent naming and lineage posture plan to be
    /// validated and minted by Relational's commit finalization authority
    /// against Relational's own branch lineage state.
    pub fn attach_naming_plan(&mut self, plan: crate::lineage::data::CommitNamingPlan) {
        self.naming_plan = Some(std::sync::Arc::new(plan));
    }

    /// Stages one owned input batch under an explicit physical allocation policy.
    /// Index/footprint backing is admitted before semantic publication; nested
    /// input/key heaps and the existing input directory remain separate owners.
    pub fn push_batch(
        &mut self,
        batch: WorkerIntentBatch,
        policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
    ) -> Result<(), super::RelationalTransactionStagingDenial> {
        policy.check_live()?;
        self.admit_batch_authority(&batch)?;
        self.stage_admitted_batch(batch, policy)
    }

    /// Stage a batch whose authority its caller has admitted. Recovery replays
    /// what a live transaction was already admitted to carry.
    fn stage_admitted_batch(
        &mut self,
        batch: WorkerIntentBatch,
        policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
    ) -> Result<(), super::RelationalTransactionStagingDenial> {
        let (index, footprint) = self
            .overlay
            .prepare_stage(&batch, &self.footprint, policy)?;
        self.overlay.reserve_input_directory()?;
        policy.check_live()?;
        self.overlay.stage(batch, index);
        self.footprint = footprint;
        self.last_merged_plan = None;
        Ok(())
    }

    pub(super) fn admit_batch_authority(
        &self,
        batch: &WorkerIntentBatch,
    ) -> Result<(), super::RelationalTransactionStagingDenial> {
        for intent in &batch.intents {
            self.admit_carried_identities(intent)?;
        }
        self.admit_materialization_batch(batch)
    }

    fn admit_materialization_batch(
        &self,
        batch: &WorkerIntentBatch,
    ) -> Result<(), super::RelationalTransactionStagingDenial> {
        let mode = self.intent.materialization_mode();
        for intent in &batch.intents {
            let crate::transactions::data::MutationIntent::Materialization(intent) = intent else {
                if mode.is_some() {
                    return Err(
                        super::RelationalTransactionStagingDenial::MaterializationModeMismatch,
                    );
                }
                continue;
            };
            let Some(mode) = mode else {
                return Err(
                    super::RelationalTransactionStagingDenial::MaterializationAuthorityRequired,
                );
            };
            let matches_mode = match mode {
                super::RelationalMaterializationTransactionMode::Suspend => intent.is_suspension(),
                super::RelationalMaterializationTransactionMode::Rematerialize => {
                    intent.is_rematerialization()
                }
            };
            if !matches_mode {
                return Err(super::RelationalTransactionStagingDenial::MaterializationModeMismatch);
            }
        }
        Ok(())
    }

    fn admit_carried_identities(
        &self,
        intent: &crate::transactions::data::MutationIntent,
    ) -> Result<(), super::RelationalTransactionStagingDenial> {
        if self.intent.carries_identities() {
            return Ok(());
        }
        use worth_relational_storage::internal_port::runtime::state::subsystems::record_identity::allocation_source::AllocationSource;
        match AllocationSource::of(intent)
            .iter()
            .find_map(AllocationSource::carried)
        {
            Some(record) => Err(
                super::RelationalTransactionStagingDenial::CarriedIdentityAuthorityRequired {
                    record,
                },
            ),
            None => Ok(()),
        }
    }

    pub(crate) fn batches(&self) -> &[WorkerIntentBatch] {
        self.overlay.batches()
    }

    pub fn commit(
        self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &crate::runtime::RelationalRuntime,
    ) -> Result<
        crate::transactions::data::CommitResult,
        crate::transactions::data::TransactionCommitError,
    > {
        runtime.commit_branch_transaction(execution, self)
    }

    /// Validates and prepares this transaction through the normal commit
    /// boundary, then discards the prepared candidate and its reservations.
    /// The receipt describes the discarded Native candidate.
    pub fn dry_run(
        self,
        lease: &worth_execution::ExecutionResourceLease<'_>,
        runtime: &crate::runtime::RelationalRuntime,
    ) -> Result<
        crate::mvcc::DiscardedRelationalCommitCandidate,
        crate::transactions::data::TransactionCommitError,
    > {
        let execution = worth_execution::ExecutionRequest::leased(lease);
        let proposal = self.validate(&execution, runtime)?;
        let candidate = runtime.prepare_validated_proposal(&execution, proposal)?;
        runtime.discard_prepared_candidate(candidate)
    }

    pub fn validate(
        self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &crate::runtime::RelationalRuntime,
    ) -> Result<
        crate::mvcc::ValidatedRelationalProposal,
        crate::transactions::data::TransactionCommitError,
    > {
        runtime.validate_branch_transaction(execution, self)
    }
}
