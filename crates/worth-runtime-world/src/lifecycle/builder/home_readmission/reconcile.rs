//! Reconstruct exact references in structural order while retaining every acquired owner.
use crate::durability::{
    WorldDurableMediumBinding, WorldNativeReadmissionCustody, WorldReadmissionDenial as Denial,
    WorldRecord, WorldRecoveredJournalState,
};
use crate::lifecycle::owner::RuntimeWorldOwnerRoot;
use crate::retention::frontier_index::{PublishedFrontierRoot, PublishedFrontiers};
use std::sync::Arc;
use worth_execution::ExecutionOrderedMap;
use worth_foundational::facade::{
    DurableProductBranchIncarnation, DurableProductReferenceGeneration,
};
use worth_relational::facade::durability::RecoveredRelationalRuntimeAuthority;
mod branch_closure;
mod creation;
use branch_closure::reconcile_branch_closure;
mod recovered_references;
use recovered_references::{key_of, Descriptors};
mod reference_policy;
use recovered_references::{find, insert};
mod root_selection;
use root_selection::install_adopted_root;
mod horizon;
mod navigation;
mod signal_selection;
#[cfg(test)]
pub(crate) use horizon::require_retained_native_predecessor;
mod unpublished;
mod unresolved_creation;

type ReferenceKey = (
    DurableProductBranchIncarnation,
    DurableProductReferenceGeneration,
);
type Observations = ExecutionOrderedMap<ReferenceKey, crate::branch::ProductBranchObservation>;
type Points =
    ExecutionOrderedMap<ReferenceKey, worth_signal::facade::durability::SignalRecordedSourcePoint>;
pub(super) fn reconcile<D, I, E, Ctx, T>(
    root: &RuntimeWorldOwnerRoot<D, I, E, Ctx, T>,
    binding: &Arc<WorldDurableMediumBinding>,
    recovered: &WorldRecoveredJournalState,
    native: &worth_relational::facade::runtime::RelationalRuntime,
    authority: &RecoveredRelationalRuntimeAuthority,
    effects: super::native_effects::ReadmittedNativeEffects,
    signal_effects: super::signal_effects::ReadmittedSignalEffects,
    creation_forks: super::creation_effects::UnresolvedCreationForks,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<(), Denial>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    let mut custody = WorldNativeReadmissionCustody::allocate(
        execution,
        recovered.branches.len() + recovered.occurrences.len(),
        recovered.occurrences.len(),
        recovered.opens.len(),
        recovered.creations.len(),
    )?;
    custody.history = Some(root.state.history.clone());
    custody.branches = Some(root.state.branches.clone());
    custody.recovery = Some(root.state.recovery.clone());
    let result = (|| {
        let signal = root
            .state
            .signal
            .authored()
            .ok_or(Denial::AuthoredSignalRequired)?;
        let mut observations = Observations::default();
        let mut points = Points::default();
        let mut descriptors = Descriptors::default();
        let mut horizon = horizon::HorizonContext::default();
        let mut signal_selection = signal_selection::RecoveredSignalSelection::default();
        for key in recovered.admitted_order.values() {
            let reference = recovered
                .references
                .get(key)
                .ok_or(Denial::MissingPredecessor)?;
            execution.consult().map_err(|cause| {
                Denial::Medium(crate::durability::WorldDurableMediumDenial::Request(cause))
            })?;
            if matches!(&reference.record().record, WorldRecord::OpenAttempt(_)) {
                signal_selection.note_publication(reference.event_position(), recovered);
            }
            let commit_id = reference.fields().2;
            descriptors.note_origin(commit_id, key, execution)?;
            if recovered.retired_history.contains_key(&commit_id) {
                horizon.note_disposed(
                    root,
                    key,
                    &reference.record().record,
                    reference.event_position(),
                    recovered,
                    native,
                    authority,
                    &effects,
                    &mut descriptors,
                    &mut points,
                    execution,
                )?;
                continue;
            }
            let (observation, after, point) = match &reference.record().record {
                WorldRecord::Branch {
                    head, components, ..
                } => {
                    horizon.root_incarnation = Some(head.incarnation);
                    horizon.bridges.insert(key.0, components.bridge.clone());
                    horizon.native_branches.insert(
                        key.0,
                        components.relational.descriptor().branch_id().clone(),
                    );
                    let native_basis = authority
                        .admit_recorded_component(execution, native, &components.relational)
                        .map_err(|cause| Denial::NativeComponent(Box::new(cause)))?;
                    let index = custody.roots.len();
                    custody.roots.push(Some(native_basis));
                    let admitted_signal = signal
                        .source_port()
                        .readmit_source_point(components.signal.point(), execution)
                        .map_err(|cause| Denial::SignalSource(Box::new(cause)))?;
                    let bridge = root
                        .state
                        .bridge
                        .as_ref()
                        .expect("installed correspondence")
                        .readmit_recorded_runtime_world_baseline(
                            &components.bridge,
                            admitted_signal.basis(),
                        )
                        .map_err(Denial::BridgeBaseline)?;
                    let (observed, origin) = root.install_readmitted_root(
                        reference.record(),
                        custody.roots[index]
                            .take()
                            .expect("actual acquired Native root"),
                        admitted_signal,
                        bridge,
                        execution,
                    )?;
                    custody.checkpoint_origins.push(origin);
                    (
                        observed,
                        components.relational.clone(),
                        components.signal.point().clone(),
                    )
                }
                WorldRecord::BranchCreated(created) => {
                    horizon
                        .bridges
                        .insert(key.0, created.components.bridge.clone());
                    horizon.native_branches.insert(
                        key.0,
                        created
                            .components
                            .relational
                            .descriptor()
                            .branch_id()
                            .clone(),
                    );
                    horizon.note_creation_head(key.0, created);
                    if let Ok(before) = find(&observations, &created.intent.source) {
                        let before_native = descriptors
                            .get(&created.intent.source)
                            .ok_or(Denial::MissingPredecessor)?;
                        let source_point = points
                            .get(&key_of(&created.intent.source))
                            .ok_or(Denial::MissingPredecessor)?;
                        let observed = creation::install(
                            root,
                            created,
                            before,
                            before_native,
                            source_point,
                            native,
                            authority,
                            &mut custody,
                            execution,
                        )?;
                        (
                            observed,
                            created.components.relational.clone(),
                            created.components.signal.point().clone(),
                        )
                    } else {
                        let before_native = descriptors
                            .get(&created.intent.source)
                            .ok_or(Denial::MissingPredecessor)?;
                        let source_point = points
                            .get(&key_of(&created.intent.source))
                            .ok_or(Denial::MissingPredecessor)?;
                        horizon.install_surviving_created(
                            root,
                            created,
                            before_native,
                            source_point,
                            native,
                            authority,
                            &mut custody,
                            execution,
                        )?
                    }
                }
                WorldRecord::OpenAttempt(open) => {
                    if let Ok(before) = find(&observations, &open.expected) {
                        let occurrence = recovered
                            .occurrences
                            .get(&reference.event_position())
                            .ok_or(Denial::MissingPredecessor)?;
                        let before_native = descriptors
                            .get(&open.expected)
                            .ok_or(Denial::MissingPredecessor)?;
                        let (owners, after) = super::occurrence_owners::readmit(
                            occurrence,
                            before_native,
                            signal,
                            native,
                            authority,
                            &effects,
                            execution,
                        )?;
                        let index = custody.occurrence_owners.len();
                        custody.occurrence_owners.push(Some(owners));
                        let mut origin =
                            crate::durability::PreparedCheckpointOccurrence::prepare(execution)
                                .map_err(Denial::Medium)?;
                        let record = match root.prepare_readmitted_occurrence(
                            execution,
                            before,
                            occurrence,
                            custody.occurrence_owners[index]
                                .take()
                                .expect("same actual owners"),
                            before.basis().correspondence_basis().clone(),
                        ) {
                            Ok(value) => value,
                            Err((owners, cause)) => {
                                custody.occurrence_owners[index] = Some(owners);
                                return Err(cause);
                            }
                        };
                        custody.records.push(record.clone());
                        let selected =
                            root.install_readmitted_occurrence(&record, &mut custody.capacities)?;
                        origin.bind(
                            selected.selected_commit().ordinal(),
                            selected.basis(),
                            selected
                                .fork_checkpoint_history()
                                .map_err(|_| Denial::RecoveryCapacity)?,
                        );
                        custody.checkpoint_occurrences.push(origin);
                        let point = match occurrence.owners().signal() {
                            Some(actual) => actual.point().clone(),
                            None => points
                                .get(&(open.expected.incarnation, open.expected.generation))
                                .ok_or(Denial::MissingPredecessor)?
                                .clone(),
                        };
                        (selected, after, point)
                    } else {
                        horizon.install_surviving_open(
                            root,
                            key,
                            open,
                            reference.event_position(),
                            recovered,
                            &descriptors,
                            &points,
                            native,
                            authority,
                            &effects,
                            &mut custody,
                            execution,
                        )?
                    }
                }
                WorldRecord::Navigated(step) => {
                    let installed = navigation::Installed {
                        observations: &observations,
                        descriptors: &descriptors,
                        ancestors: &horizon.ancestors,
                    };
                    let (observed, after) =
                        navigation::install(root, step, &installed, native, authority, execution)?;
                    let selected = descriptors
                        .origin(&step.selected.commit)
                        .ok_or(Denial::MissingPredecessor)?;
                    let point = points.get(selected).ok_or(Denial::MissingPredecessor)?;
                    let before = points
                        .get(&key_of(&step.expected))
                        .ok_or(Denial::MissingPredecessor)?;
                    signal_selection.note_navigation(
                        before,
                        point,
                        observed.basis().signal_basis(),
                    );
                    (observed, after, point.clone())
                }
                WorldRecord::Owner { .. }
                | WorldRecord::Occurrence { .. }
                | WorldRecord::Released { .. }
                | WorldRecord::Continued { .. }
                | WorldRecord::PlannedSignalLeg(_)
                | WorldRecord::CreationIntent(_)
                | WorldRecord::CreationReleased { .. }
                | WorldRecord::BranchClosed { .. }
                | WorldRecord::RootAdopted { .. }
                | WorldRecord::ReferencePolicy(_)
                | WorldRecord::HistoryRetired { .. } => return Err(Denial::BranchLineage),
            };
            horizon
                .ancestors
                .insert(commit_id, (observation.clone(), 0));
            horizon.branch_heads.insert(key.0, observation.clone());
            custody.observations.push(observation.clone());
            insert(&mut observations, key, &observation, execution)?;
            descriptors.record(key, &after, execution)?;
            insert(&mut points, key, &point, execution)?;
            if let Some(retired) = recovered.retired_branches.get(&key.0)
                && retired.head().generation == key.1
            {
                reconcile_branch_closure(root, &observation, retired.is_archived())?;
            }
        }
        signal_selection.install(signal, &signal_effects, execution)?;
        install_adopted_root(root, recovered)?;
        navigation::readmit_audit(root, recovered);
        reference_policy::install(root, recovered, execution)?;
        unpublished::install(
            root,
            binding,
            recovered,
            native,
            authority,
            &effects,
            &signal_effects,
            &descriptors,
            &observations,
            &mut custody,
            execution,
        )?;
        unresolved_creation::install(
            root,
            binding,
            recovered,
            native,
            authority,
            &unresolved_creation::OwnerInventories {
                forks: &creation_forks,
                signal: &signal_effects,
            },
            &unresolved_creation::RecoveredReferences {
                observations: &observations,
                descriptors: &descriptors,
                points: &points,
            },
            &mut custody,
            execution,
        )?;
        creation::retire_admissions(&mut custody, native, execution)?;
        let mut recovered_locations =
            worth_execution::ExecutionOrderedMap::<u64, (u64, [u8; 32])>::default();
        let mut recovered_frontiers = PublishedFrontiers::default();
        for (position, occurrence) in recovered.occurrences.iter() {
            let root = PublishedFrontierRoot::new(
                occurrence.open().commit.ordinal(),
                Some(*occurrence.location().digest()),
            );
            recovered_frontiers
                .record(*position, occurrence.stamp().observed, root)
                .map_err(|_| Denial::JournalSourceMismatch)?;
            let attempt = occurrence.open().association.attempt().ordinal();
            let cell = WorldDurableMediumBinding::prepare_occurrence_location(attempt, execution)
                .map_err(Denial::Medium)?;
            if recovered_locations.insert_vacant_prepared(cell).is_ok() {
                let _ = recovered_locations.set_existing_unique(
                    &attempt,
                    (
                        occurrence.location().position(),
                        *occurrence.location().digest(),
                    ),
                );
            }
        }
        // All fallible readmission steps have succeeded.
        for origin in custody.checkpoint_origins.drain(..) {
            binding.retain_checkpoint_origin(origin);
        }
        for origin in custody.checkpoint_occurrences.drain(..) {
            binding.retain_checkpoint_origin(origin);
        }
        binding.install_recovered_occurrence_locations(recovered_locations);
        binding.frontiers().install_recovered(recovered_frontiers);
        binding.mark_checkpoint_origin_installed();
        Ok(())
    })();
    result.map_err(|cause| custody.refuse(cause))
}
