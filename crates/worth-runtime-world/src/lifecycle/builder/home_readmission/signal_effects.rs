//! Join every actual Signal association before constructing a serving World owner.
use crate::durability::{
    WorldDurableHomeBinding, WorldOpenComponentIntent, WorldReadmissionDenial as D,
    WorldRecoveredJournalState,
};
use std::ops::ControlFlow;
use worth_signal::facade::durability::SignalDurableBranchSourcePort;

type Points = worth_execution::ExecutionOrderedMap<
    worth_foundational::facade::DurableCompositePublicationAttemptIdentity,
    std::sync::Arc<worth_signal::facade::durability::SignalReadmittedSourcePoint>,
>;
/// Signal's own recovered inventory: original opens without an occurrence,
/// and original creations with neither a selection nor a release.
#[derive(Default)]
pub(super) struct ReadmittedSignalEffects {
    points: Points,
    creations: Points,
}
impl ReadmittedSignalEffects {
    pub(super) fn get(
        &self,
        attempt: &worth_foundational::facade::DurableCompositePublicationAttemptIdentity,
    ) -> Option<std::sync::Arc<worth_signal::facade::durability::SignalReadmittedSourcePoint>> {
        self.points.get(attempt).cloned()
    }
    /// A durable Signal effect can be ahead of the last settled World head.
    pub(super) fn unpublished_branches(
        &self,
    ) -> impl Iterator<Item = worth_foundational::facade::DurableSignalBranchIdentity> + '_ {
        self.points
            .values()
            .map(|point| point.source_point().descriptor().branch())
    }

    /// Absence is Signal's own no-effect proof for an unresolved creation.
    pub(super) fn creation(
        &self,
        attempt: &worth_foundational::facade::DurableCompositePublicationAttemptIdentity,
    ) -> Option<std::sync::Arc<worth_signal::facade::durability::SignalReadmittedSourcePoint>> {
        self.creations.get(attempt).cloned()
    }
}
pub(super) fn readmit<Dm, I, T>(
    signal: &SignalDurableBranchSourcePort<Dm, I, T>,
    recovered: &WorldRecoveredJournalState,
    binding: &WorldDurableHomeBinding,
    request: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<ReadmittedSignalEffects, D>
where
    Dm: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord + 'static,
    T: Copy + Ord + 'static,
{
    let mut effects = ReadmittedSignalEffects::default();
    let result = signal
        .inspect_associated_advances(request, |effect, point| {
            let association = effect.association().expect("associated original visitor");
            if association.attempt().owner() != binding.owner() {
                return ControlFlow::Break(D::ForeignOwner);
            }
            if let Some(intent) = recovered.creations.get(&association.attempt()) {
                let original = intent.intent();
                if &original.association != association {
                    return ControlFlow::Break(D::ConflictingCreationIntent);
                }
                let crate::branch::SignalBranchCreationPlan::ForkExact { target } = &original.signal else {
                    return ControlFlow::Break(D::CreationEvidenceMismatch);
                };
                match effect.change() {
                    worth_signal::facade::durability::SignalAuthoredBranchChange::Created { name, parent: Some(_) }
                        if name == target.as_str() => {}
                    worth_signal::facade::durability::SignalAuthoredBranchChange::Created { .. }
                    | worth_signal::facade::durability::SignalAuthoredBranchChange::Advanced
                    | worth_signal::facade::durability::SignalAuthoredBranchChange::SnapshotCaptured
                    | worth_signal::facade::durability::SignalAuthoredBranchChange::Restored
                    | worth_signal::facade::durability::SignalAuthoredBranchChange::Retired =>
                        return ControlFlow::Break(D::CreationEvidenceMismatch),
                }
                // A durable release is published only for never-submitted owners.
                if recovered.creation_releases.contains_key(&association.attempt()) {
                    return ControlFlow::Break(D::CreationEvidenceMismatch);
                }
                let Some(selected) = recovered.created.get(&association.attempt()) else {
                    return admit(&mut effects.creations, &association.attempt(), signal, point, request);
                };
                if selected.created().components.signal.point().reference() != effect.reference() {
                    return ControlFlow::Break(D::CreationEvidenceMismatch);
                }
                return ControlFlow::Continue(());
            }
            let Some(open) = recovered.opens.get(&association.attempt()) else {
                return ControlFlow::Break(D::OrphanSignalAssociation);
            };
            if &open.association != association {
                return ControlFlow::Break(D::ConflictingOpenAttempt);
            }
            match open.component_intent {
                WorldOpenComponentIntent::RelationalOnly => {
                    return ControlFlow::Break(D::OccurrenceEvidenceMismatch)
                }
                WorldOpenComponentIntent::SignalOnly
                | WorldOpenComponentIntent::RelationalAndSignal => {}
            }
            let Some(head) = recovered.history.get(&open.commit) else {
                // An unpublished original retains its actual Signal effect.
                return admit(&mut effects.points, &association.attempt(), signal, point, request);
            };
            // Occurrence admission binds this commit to the journal position
            // of its evidence. Resolve both keys once per associated advance.
            if !head.represents_open(open.open()) {
                return ControlFlow::Break(D::OccurrenceEvidenceMismatch);
            }
            let Some(occurrence) = recovered.occurrences.get(&head.event_position()) else {
                return ControlFlow::Break(D::OccurrenceEvidenceMismatch);
            };
            if occurrence.open() != open.open()
                || !occurrence
                    .owners()
                    .signal()
                    .is_some_and(|signal| signal.point().reference() == effect.reference())
            {
                return ControlFlow::Break(D::OccurrenceEvidenceMismatch);
            }
            ControlFlow::Continue(())
        })
        .map_err(|cause| D::SignalDiscovery(Box::new(cause)))?;
    match result {
        ControlFlow::Continue(()) => Ok(effects),
        ControlFlow::Break(cause) => Err(cause),
    }
}

/// Readmit one original's actual Signal point; an original owns at most one.
fn admit<Dm, I, T>(
    points: &mut Points,
    attempt: &worth_foundational::facade::DurableCompositePublicationAttemptIdentity,
    signal: &SignalDurableBranchSourcePort<Dm, I, T>,
    point: &worth_signal::facade::durability::SignalRecordedSourcePoint,
    request: &worth_execution::ExecutionRequest<'_, '_>,
) -> ControlFlow<D>
where
    Dm: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord + 'static,
    T: Copy + Ord + 'static,
{
    let actual = match signal.readmit_source_point(point, request) {
        Ok(actual) => std::sync::Arc::new(actual),
        Err(cause) => return ControlFlow::Break(D::SignalSource(Box::new(cause))),
    };
    if points.contains_key(attempt) {
        return ControlFlow::Break(D::OccurrenceEvidenceMismatch);
    }
    match points.insert_cloned_native_for_request(attempt, &actual, *request) {
        Ok(_) => ControlFlow::Continue(()),
        Err(cause) => ControlFlow::Break(D::Medium(
            crate::durability::WorldDurableMediumDenial::Ordered(cause),
        )),
    }
}
