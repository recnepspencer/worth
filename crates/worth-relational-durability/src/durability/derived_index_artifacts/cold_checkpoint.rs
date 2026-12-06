//! Closeable deferred index custody authenticates the exact original member.
use super::{restore_checkpoint_index_generations, DerivedIndexCheckpointArtifacts};
use crate::durability::data::RelationalCheckpointDirectory;
use contracts::durability::checkpoint_admission::refusal::RelationalCheckpointAdmissionRefusal as Admission;
use contracts::durability::data::recovery_stop::RelationalRecoveryStop as Stop;
use contracts::execution::denial_cause::RelationalExecutionDenialCause;
use contracts::storage::data::storage_unavailable::{
    RelationalStorageSubject, RelationalStorageUnavailable,
    RelationalStorageUnavailableCause as Cause, RelationalStorageUnavailableCauseOwnerPort as _,
};
use std::sync::{Arc, Mutex};
use worth_relational_branch::internal_port::validation::candidate_source::image::checkpoint::{
    AdmittedManagedIndexCheckpoint, AdmittedManagedIndexCheckpointOwnerPort as _,
    ManagedIndexCheckpointArtifact,
};
use worth_relational_branch::internal_port::visibility::materialization::read_records::reader::positioned_snapshot::PositionedRelationalSnapshot;
use worth_relational_branch::internal_port::indexes::data::DerivedIndexArtifacts;
use worth_relational_branch::internal_port::runtime::state::subsystems::history::HistorySubsystem;
use worth_relational_contracts::internal_port as contracts;
use worth_relational_indexes::internal_port::runtime::state::subsystems::indexing::IndexingState;
use worth_relational_storage::internal_port::runtime::state::subsystems::services::symbol_table::RuntimeSymbolTable;
use worth_relational_storage::internal_port::storage::data::member_frame;
use worth_relational_storage::internal_port::storage::data::member_frame::MemberKind;
use worth_relational_storage::internal_port::storage::residency::demand_failure::RelationalResidencyDemandFailure as Failure;

#[path = "cold_checkpoint/member_export.rs"]
pub mod member_export;
#[path = "cold_checkpoint/source_retirement.rs"]
pub mod source_retirement;

#[derive(Debug)]
pub struct DeferredIndexImage {
    history: HistorySubsystem,
    symbols: RuntimeSymbolTable,
    schemas: crate::durability::checkpoints::region_directory::ReadmittedSchemas,
    admitted: Mutex<DeferredIndexState>,
}

#[derive(Debug)]
struct DeferredIndexState {
    data: Option<Result<Arc<IndexingState>, RelationalStorageUnavailable>>,
    /// Readmitted managed-index artifacts, by manifest entry ordinal.
    managed: std::collections::BTreeMap<usize, Arc<ManagedIndexCheckpointArtifact>>,
    directory: crate::durability::data::NativeCheckpointDirectoryEdge,
    physical: worth_relational_storage::internal_port::durability::medium::member_custody::native_source_slot::NativeSourceMemberState,
}
impl std::ops::Deref for DeferredIndexState {
    type Target = Option<Result<Arc<IndexingState>, RelationalStorageUnavailable>>;
    fn deref(&self) -> &Self::Target {
        &self.data
    }
}
impl std::ops::DerefMut for DeferredIndexState {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.data
    }
}

impl DeferredIndexImage {
    pub fn readmit_into_snapshot(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        snapshot: &mut IndexingState,
    ) -> Result<(), Failure> {
        let admitted = self.readmit(execution)?;
        snapshot.merge_checkpoint_image(&admitted);
        Ok(())
    }

    pub fn has_managed_sources(&self) -> bool {
        !self.directory().manifest.managed_indexes.is_empty()
    }

    pub fn readmit_managed_scope(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        selected: &PositionedRelationalSnapshot,
        schema: contracts::schema::data::SchemaVersionId,
        program: [u8; 32],
        scope: contracts::identity::data::EntityId,
    ) -> Result<Option<AdmittedManagedIndexCheckpoint>, Failure> {
        contracts::execution::request_custody::check_request(execution)
            .map_err(Failure::Request)?;
        let Some(commit) = selected.commit_id() else {
            return Ok(None);
        };
        let directory = self.directory();
        let Some(ordinal) = directory.manifest.managed_indexes.iter().position(|entry| {
            entry.program == program
                && entry.scope == scope
                && entry.position.schema == schema
                && &entry.position.branch == selected.branch_id()
                && entry.position.commit == commit
                && entry.position.version == selected.version_id().0
        }) else {
            return Ok(None);
        };
        let subject = storage_subject(&directory);
        let refusal = |cause| RelationalStorageUnavailable { subject, cause };
        let mut admitted = self
            .admitted
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let found = match admitted.managed.get(&ordinal) {
            Some(artifact) => artifact.clone(),
            None => {
                let entry = &directory.manifest.managed_indexes[ordinal];
                let artifact = Arc::new(
                    read_managed_entry(&directory, entry, execution)
                        .map_err(|stop| map_recovery_stop(stop, refusal))?,
                );
                admitted.managed.insert(ordinal, artifact.clone());
                artifact
            }
        };
        drop(admitted);
        let roots = &directory.manifest.roots;
        let exact_component = roots
            .binary_search_by_key(&commit, |entry| entry.commit_id)
            .ok()
            .is_some_and(|index| {
                roots[index].recorded_components.iter().any(|basis| {
                    super::managed_position::position(basis, schema)
                        .ok()
                        .flatten()
                        .as_ref()
                        == Some(&found.position)
                })
            });
        if !exact_component {
            return Err(refusal(Cause::Damaged).into());
        }
        self.history
            .validate_recovered_scoped_index_basis(
                execution,
                selected.branch_id(),
                commit,
                selected.version_id(),
                schema,
            )
            .map_err(|stop| map_recovery_stop(stop, refusal))?;
        Ok(Some(AdmittedManagedIndexCheckpoint::readmitted(
            found,
            selected.clone(),
        )))
    }

    pub fn history(&self) -> &HistorySubsystem {
        &self.history
    }

    pub(crate) fn readmit_basis_roots(
        &self,
        directory: Arc<RelationalCheckpointDirectory>,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        bases: &[contracts::indexes::data::basis_checkpoint::IndexBasisCheckpoint],
    ) -> Result<(), Stop> {
        super::basis_root_readmission::readmit_basis_roots(
            self.symbols.clone(),
            request,
            bases,
            directory,
            &self.history,
            self.schemas.clone(),
        )
    }

    pub fn readmit(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Arc<IndexingState>, Failure> {
        contracts::execution::request_custody::check_request(execution)
            .map_err(Failure::Request)?;
        let directory = self.directory();
        let mut admitted = self
            .admitted
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(result) = &**admitted {
            return result.clone().map_err(Into::into);
        }
        let refusal = |cause| RelationalStorageUnavailable {
            subject: RelationalStorageSubject::Index(
                directory.manifest.index_definitions.first().map_or(
                    contracts::indexes::data::definition::DerivedIndexId(0),
                    |definition| definition.index_id,
                ),
            ),
            cause,
        };
        let result =
            contracts::storage::substrate::maintenance::reconstruction::ReconstructionLane::enter_reconstruction(
                |lane| {
                    let key = directory.manifest.derived_indexes;
                    let bytes = directory
                        .source
                        .read_member(key, 1 << 30)
                        .map_err(refusal)?;
                    let payload = member_frame::decode(&bytes, key, MemberKind::DerivedIndex)
                        .map_err(refusal)?;
                    let (legacy, checkpoint, format): (
                        DerivedIndexArtifacts,
                        Option<DerivedIndexCheckpointArtifacts>,
                        u16,
                    ) = rmp_serde::from_slice(payload).map_err(|_| refusal(Cause::Damaged))?;
                    if !DerivedIndexCheckpointArtifacts::supports_outer_format(format, checkpoint.is_some()) {
                        return Err(refusal(Cause::Damaged).into());
                    }
                    let mut state = IndexingState::default();
                    state.restore_generation_frontier(directory.manifest.index_generation_frontier);
                    state
                        .readmit_checkpoint_catalog(
                            &directory.manifest.index_definitions.ordinary_owned_copy(),
                            directory.manifest.index_definition_frontier,
                        )
                        .map_err(|_| refusal(Cause::Damaged))?;
                    let map_stop = |stop| map_recovery_stop(stop, refusal);
                    restore_checkpoint_index_generations(
                        execution,
                        lane,
                        &mut state,
                        &self.history,
                        &legacy,
                        checkpoint.as_ref(),
                        directory.manifest.index_generation_frontier,
                    ).map_err(map_stop)?;
                    if let Some(checkpoint) = &checkpoint {
                        use worth_relational_indexes::internal_port::indexes::authority::checkpoint_admission::{
                            require_checkpoint_index_basis_order, restore_authenticated_checkpoint_index_basis,
                        };
                        let bases = checkpoint.bases();
                        require_checkpoint_index_basis_order(execution, bases).map_err(map_stop)?;
                        self.readmit_basis_roots(directory.clone(), execution, bases).map_err(map_stop)?;
                        for basis in bases {
                            restore_authenticated_checkpoint_index_basis(execution, &self.history, &mut state, basis)
                                .map_err(map_stop)?;
                        }
                    }
                    contracts::execution::request_custody::check_request(execution)
                        .map_err(Failure::Request)?;
                    Ok(Arc::new(state))
                },
            );
        match &result {
            Ok(state) => {
                **admitted = Some(Ok(state.clone()));
            }
            Err(Failure::StorageUnavailable(failure)) if failure.cause.is_proven_damage() => {
                **admitted = Some(Err(*failure));
            }
            Err(Failure::StorageUnavailable(_))
            | Err(Failure::Request(_) | Failure::Content(_)) => {}
        }
        result
    }
}

fn map_recovery_stop(
    stop: Stop,
    refusal: impl Fn(Cause) -> RelationalStorageUnavailable,
) -> Failure {
    match stop {
        Stop::Request(cause) => Failure::Request(cause),
        Stop::Content(cause) => Failure::Content(cause),
        Stop::Durability(error) => Failure::StorageUnavailable(
            error
                .storage_unavailable
                .unwrap_or_else(|| refusal(Cause::Damaged)),
        ),
        Stop::AdmissionImage(
            Admission::OwnerUnavailable
            | Admission::MissingArtifact
            | Admission::MissingCaptureOrigin,
        ) => Failure::StorageUnavailable(refusal(Cause::SourceUnavailable)),
        Stop::Allocation(cause) => match cause.classify() {
            worth_execution::ExecutionAllocationDenialClass::Request(cause) => {
                Failure::Request(cause.into())
            }
            worth_execution::ExecutionAllocationDenialClass::Physical(_) => {
                Failure::Request(RelationalExecutionDenialCause::AllocationFailed)
            }
        },
        Stop::AdmissionImage(_) => Failure::StorageUnavailable(refusal(Cause::Damaged)),
    }
}

pub struct PreparedIndexImage {
    directory: Arc<RelationalCheckpointDirectory>,
    placement: worth_relational_storage::internal_port::durability::medium::member_custody::RelationalDurableMemberCustody,
    state: IndexingState,
}

impl PreparedIndexImage {
    pub fn prepare(
        directory: Arc<RelationalCheckpointDirectory>,
    ) -> Result<Self, RelationalStorageUnavailable> {
        let members: Vec<_> = std::iter::once(directory.manifest.derived_indexes)
            .chain(
                directory
                    .manifest
                    .managed_indexes
                    .iter()
                    .flat_map(|entry| entry.chunks.iter().copied()),
            )
            .collect();
        let placement = directory.source.retain_members(&members).map_err(|cause| {
            RelationalStorageUnavailable {
                subject: storage_subject(&directory),
                cause,
            }
        })?;
        let mut state = IndexingState::default();
        state.restore_generation_frontier(directory.manifest.index_generation_frontier);
        state
            .readmit_checkpoint_catalog(
                &directory.manifest.index_definitions.ordinary_owned_copy(),
                directory.manifest.index_definition_frontier,
            )
            .map_err(|_| RelationalStorageUnavailable {
                subject: RelationalStorageSubject::Index(
                    contracts::indexes::data::definition::DerivedIndexId(0),
                ),
                cause: Cause::Damaged,
            })?;
        Ok(Self {
            directory,
            placement,
            state,
        })
    }

    pub fn admit(
        self,
        history: HistorySubsystem,
        symbols: RuntimeSymbolTable,
        schemas: crate::durability::checkpoints::region_directory::ReadmittedSchemas,
    ) -> (IndexingState, Arc<DeferredIndexImage>) {
        let Self {
            directory,
            placement,
            state,
        } = self;
        (
            state,
            Arc::new(DeferredIndexImage {
                admitted: Mutex::new(DeferredIndexState {
                    physical: worth_relational_storage::internal_port::durability::medium::member_custody::native_source_slot::NativeSourceMemberState::new(
                        directory.source.clone(),
                        placement,
                    ),
                    directory: crate::durability::data::NativeCheckpointDirectoryEdge::new(
                        directory,
                    ),
                    data: None,
                    managed: Default::default(),
                }),
                history,
                symbols,
                schemas,
            }),
        )
    }
}

/// Streams one entry's chunks through the decoder, one chunk member at a
/// time, and refuses an artifact whose identity is not the entry's.
pub(crate) fn read_managed_entry(
    directory: &RelationalCheckpointDirectory,
    entry: &crate::durability::data::RelationalManagedIndexCheckpointEntry,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<ManagedIndexCheckpointArtifact, Stop> {
    let subject = storage_subject(directory);
    let refusal = |cause| RelationalStorageUnavailable { subject, cause };
    let artifact =
        crate::durability::log::native_checkpoint_codec::managed_index_chunks::read_artifact(
            &entry.chunks,
            |chunk| {
                directory
                    .source
                    .read_member(chunk, chunk.length)
                    .map_err(|cause| refusal(cause).into())
            },
            subject,
            execution,
        )?;
    if artifact.program != entry.program
        || artifact.scope != entry.scope
        || artifact.position != entry.position
    {
        return Err(refusal(Cause::Damaged).into());
    }
    Ok(artifact)
}

pub fn storage_subject(directory: &RelationalCheckpointDirectory) -> RelationalStorageSubject {
    RelationalStorageSubject::Index(directory.manifest.index_definitions.first().map_or(
        contracts::indexes::data::definition::DerivedIndexId(0),
        |d| d.index_id,
    ))
}
