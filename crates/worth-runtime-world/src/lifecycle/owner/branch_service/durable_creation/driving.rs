//! Drive the acknowledged original; retain each authentic owner result before proceeding.
use super::*;
use crate::durability::WorldDurablePublicationStop as Stop;
impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    pub(super) fn advance_durable_creation(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        custody: &mut ActiveAttemptCustody,
        body: &mut WorldDurableCreationCustody,
        cancellation: &RuntimeWorldCancellationToken,
    ) -> Result<(), RuntimeWorldBranchAdmissionDenial> {
        use RuntimeWorldBranchAdmissionDenial as Denial;
        if body.witness.installed_commit().is_some() {
            self.finish_installed_creation(custody, body);
            return Ok(());
        }
        if body.phase == CreationPhase::Intent {
            match body.binding.publish(&body.subject, execution) {
                Ok(actual) => {
                    body.permit
                        .as_mut()
                        .expect("original source")
                        .acknowledge_intent(actual);
                    body.phase = CreationPhase::Owners;
                }
                Err(Stop::Refused(actual)) => {
                    let retired = body
                        .permit
                        .take()
                        .expect("original source")
                        .proven_no_effect(actual.proof());
                    body.no_effect = Some(
                        crate::lifecycle::RuntimeWorldBranchCreationNoEffect::from_original(actual),
                    );
                    body.phase = CreationPhase::NoEffect;
                    drop(retired);
                    return Err(Denial::OwnerUnavailable);
                }
                Err(Stop::Pending | Stop::Busy) => return Err(Denial::OwnerUnavailable),
                Err(
                    Stop::Unresolved | Stop::EvidenceRequired | Stop::BlockedByPriorBarrier { .. },
                ) => {
                    body.phase = CreationPhase::ReopenRequired;
                    return Err(Denial::OwnerUnavailable);
                }
            }
        }
        if body.phase == CreationPhase::Owners && cancellation.is_cancelled() {
            body.prepare_unsubmitted_release(execution)?;
        }
        if body.phase == CreationPhase::Releasing {
            body.drive_unsubmitted_release(execution)?;
            return Ok(());
        }
        if body.phase == CreationPhase::Owners {
            self.drive_creation_forks(
                execution,
                super::super::creation_forks::CreationOwnerForks::Durable { custody, body },
                cancellation,
            )
            .map_err(|stop| stop.denial)?;
            self.prepare_creation_selection(execution, custody, body)?;
            body.phase = CreationPhase::Prepared;
        }
        if body.phase == CreationPhase::Prepared {
            // The fork was judged before owners forked; it is admitted here,
            // right before its selection record carries the plan, so no
            // head move is held while owners fork or a creation is retained.
            let child = *custody.creation_snapshot().selected_commit();
            let mut admitted = self.admit_planned_fork(
                &crate::head_move::planned_fork_head_move(
                    &body.source,
                    body.plan.relational().fork_target(),
                )
                .heading(child),
            )?;
            let _offer = admitted
                .offer_durable(
                    &body.binding,
                    worth_foundational::facade::WorldDurableJournal::Branches,
                )
                .map_err(|_| Denial::OwnerUnavailable)?;
            custody.return_commit_admission(admitted);
            match body.binding.publish(
                body.selected.as_ref().expect("prepared selection"),
                execution,
            ) {
                Ok(actual) => {
                    body.permit
                        .as_mut()
                        .expect("same source")
                        .acknowledge_disposition(actual);
                    body.phase = CreationPhase::Selected;
                }
                Err(Stop::Pending | Stop::Busy) => {
                    // The offer settled without effect; the retry re-admits.
                    custody.forget_commit_admission();
                    return Err(Denial::OwnerUnavailable);
                }
                Err(
                    Stop::Refused(_)
                    | Stop::Unresolved
                    | Stop::EvidenceRequired
                    | Stop::BlockedByPriorBarrier { .. },
                ) => {
                    body.phase = CreationPhase::ReopenRequired;
                    return Err(Denial::OwnerUnavailable);
                }
            }
        }
        if body.phase == CreationPhase::Selected {
            // Every owner call, encoding and pin acquisition precedes this ACK.
            custody.install_durable_creation_cell(
                &mut body.reservation,
                body.permit.as_mut().expect("same source"),
                &body.source,
                body.branch.clone(),
                body.incarnation,
            );
            self.finish_installed_creation(custody, body);
        }
        match body.phase {
            CreationPhase::Performed | CreationPhase::Released => Ok(()),
            CreationPhase::Intent
            | CreationPhase::Owners
            | CreationPhase::Releasing
            | CreationPhase::Prepared
            | CreationPhase::Selected
            | CreationPhase::NoEffect
            | CreationPhase::ReopenRequired => Err(Denial::OwnerUnavailable),
        }
    }
    fn finish_installed_creation(
        &self,
        custody: &mut ActiveAttemptCustody,
        body: &mut WorldDurableCreationCustody,
    ) {
        let observation = custody.creation_checkpoint_observation();
        if let Some(permit) = body.permit.as_mut() {
            permit.complete_installed_destination(observation.snapshot());
        }
        if let Some(completion) = body.completion.as_mut() {
            completion.completed(&body.source, &observation);
        }
        body.completion = None;
        if let Some(origin) = body.origin.take() {
            body.binding.retain_checkpoint_occurrence(origin);
        }
        body.phase = CreationPhase::Performed;
    }
}
