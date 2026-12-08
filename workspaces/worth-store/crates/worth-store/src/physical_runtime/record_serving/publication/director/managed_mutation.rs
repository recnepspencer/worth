use std::sync::Arc;

use worth_proof::NonEmpty;

use super::RecordPublicationDirector;
use crate::physical_runtime::durability::{
    PhysicalMutationCheckpoint, PhysicalPublicationAdmissionDenial, WalCommitRequirement,
};
use crate::physical_runtime::{
    CompletedPhysicalMutationFact, DataSettledPhysicalMutationMembers,
    IndeterminatePhysicalMutation, PhysicalCurrentRootAdvanceOutcome, PhysicalDataDispatchOutcome,
    PhysicalDataSettlementOutcome, PhysicalDurabilityGroupBasis, PhysicalMutationAttempt,
    PhysicalMutationIndeterminateStage, PhysicalMutationProgressPhase,
    PhysicalMutationProvenNoEffectCause, PhysicalMutationTerminalFact,
    PhysicalRootNamespaceDurabilityOutcome, PhysicalRootPublicationPreparationOutcome,
    PhysicalRootReplacementOutcome, PhysicalWalGroupBarrierOutcome, PreparedPhysicalMutation,
    RootNamespaceDurablePhysicalMutationMembers, RootPublicationPreparedPhysicalMutationMembers,
    RootReplacedPhysicalMutationMembers, SealedPhysicalDurabilityGroupMembers,
    WalDurablePhysicalMutation,
};
mod admission;
mod obligations;
mod pre_effect;
mod wal_admission;
mod wal_first;

use obligations::{keep_unresolved, RewriteGrowthGuard};

impl RecordPublicationDirector {
    pub(in crate::physical_runtime) fn execute_managed_mutation(
        &self,
        prepared: PreparedPhysicalMutation,
        attempt: &PhysicalMutationAttempt,
    ) -> PhysicalMutationTerminalFact {
        match self.progress_managed_mutation(prepared, attempt) {
            Ok(completed) => PhysicalMutationTerminalFact::Completed(completed),
            Err(terminal) => terminal,
        }
    }

    fn progress_managed_mutation(
        &self,
        prepared: PreparedPhysicalMutation,
        attempt: &PhysicalMutationAttempt,
    ) -> Result<Arc<CompletedPhysicalMutationFact>, PhysicalMutationTerminalFact> {
        let copy = self.compaction.copy_failure_obligation(&prepared);
        let ordered = prepared.orders_behind_pending_publication();
        let durability = prepared.wal_commit_requirement();
        let successor_pin = prepared.successor_pin().cloned();
        let pending = match self.admit_publication_original(attempt, ordered) {
            Ok(pending) => pending,
            Err((cause, detail)) => {
                return Err(self
                    .pre_effect_terminal_with_admission_detail(prepared, attempt, cause, detail))
            }
        };
        if self.rewrite_source_changed(&prepared) {
            return Err(self.pre_effect_terminal(
                prepared,
                attempt,
                PhysicalMutationProvenNoEffectCause::SourceChanged,
            ));
        }
        let mut wal_first = match self.wal_first_admission(&prepared, attempt) {
            Ok(wal_first) => wal_first,
            Err(cause) => return Err(self.pre_effect_terminal(prepared, attempt, cause)),
        };
        let mut growth = RewriteGrowthGuard::new(&self.roots.root_owner, attempt.identity());
        let appended = match self.append_managed_wal(prepared, attempt, &mut wal_first) {
            Ok(appended) => appended,
            Err(terminal) => return Err(keep_unresolved(growth, pending, terminal, copy.as_ref())),
        };
        let (basis, durable) = match self.synchronize_managed_wal(appended, durability, attempt) {
            Ok(durable) => durable,
            Err(terminal) => return Err(keep_unresolved(growth, pending, terminal, copy.as_ref())),
        };
        // The root this commit publishes may cover only WAL bytes a power
        // loss keeps, its own frame included when acknowledged unflushed.
        if !wal_first && self.roots.wal_barrier.flush_unflushed_tail().is_err() {
            let stage = PhysicalMutationIndeterminateStage::WalDurabilityBarrier;
            let terminal = indeterminate(attempt, stage, 1);
            return Err(keep_unresolved(growth, pending, terminal, copy.as_ref()));
        }
        if wal_first {
            let completed = match self.commit_managed_in_memory(basis, durable, attempt) {
                Ok(completed) => completed,
                Err(terminal) => {
                    return Err(keep_unresolved(growth, pending, terminal, copy.as_ref()));
                }
            };
            attempt.install_terminal(PhysicalMutationTerminalFact::Completed(completed.clone()));
            // Candidate growth and displaced sources settle when a
            // checkpoint publishes this commit's root.
            growth.commit();
            drop(pending);
            return Ok(completed);
        }
        let settled = match self.settle_managed_data(basis, durable, attempt) {
            Ok(settled) => settled,
            Err(terminal) => return Err(keep_unresolved(growth, pending, terminal, copy.as_ref())),
        };
        let prepared_root = match self.prepare_managed_root(settled, attempt) {
            Ok(prepared_root) => prepared_root,
            Err(terminal) => return Err(keep_unresolved(growth, pending, terminal, copy.as_ref())),
        };
        let replaced_root = match self.replace_managed_root(prepared_root, attempt) {
            Ok(replaced_root) => replaced_root,
            Err(terminal) => return Err(keep_unresolved(growth, pending, terminal, copy.as_ref())),
        };
        let durable_root = match self.synchronize_managed_root(replaced_root, attempt) {
            Ok(durable_root) => durable_root,
            Err(terminal) => return Err(keep_unresolved(growth, pending, terminal, copy.as_ref())),
        };
        let completed =
            match self.advance_managed_root(durable_root, attempt, successor_pin.as_deref()) {
                Ok(completed) => completed,
                Err(terminal) => {
                    return Err(keep_unresolved(growth, pending, terminal, copy.as_ref()))
                }
            };
        // The root owner has issued an actual completed fact. Cleanup cannot
        // erase it if a later owner panics before the worker returns.
        attempt.install_terminal(PhysicalMutationTerminalFact::Completed(completed.clone()));
        growth.commit();
        self.compaction
            .release_copy_candidate_after_source_retained();
        Ok(completed)
    }

    fn synchronize_managed_wal(
        &self,
        appended: SealedPhysicalDurabilityGroupMembers,
        durability: WalCommitRequirement,
        attempt: &PhysicalMutationAttempt,
    ) -> Result<
        (PhysicalDurabilityGroupBasis, WalDurablePhysicalMutation),
        PhysicalMutationTerminalFact,
    > {
        attempt.enter(PhysicalMutationProgressPhase::WalDurabilityBarrier);
        let durable = match self
            .roots
            .wal_barrier
            .synchronize_appended_group(appended, durability)
        {
            PhysicalWalGroupBarrierOutcome::Durable(durable) => durable,
            PhysicalWalGroupBarrierOutcome::BarrierNotStarted { .. }
            | PhysicalWalGroupBarrierOutcome::Indeterminate(_) => {
                return Err(indeterminate(
                    attempt,
                    PhysicalMutationIndeterminateStage::WalDurabilityBarrier,
                    1,
                ));
            }
        };
        let basis = durable.basis();
        let durable = one(durable.into_members());
        self.roots
            .mutations
            .reach_checkpoint(PhysicalMutationCheckpoint::AfterWalDurability);
        Ok((basis, durable))
    }

    fn settle_managed_data(
        &self,
        basis: PhysicalDurabilityGroupBasis,
        durable: WalDurablePhysicalMutation,
        attempt: &PhysicalMutationAttempt,
    ) -> Result<DataSettledPhysicalMutationMembers, PhysicalMutationTerminalFact> {
        attempt.enter(PhysicalMutationProgressPhase::DataDispatch);
        let dispatched = match self.dispatch_wal_durable_data(durable) {
            PhysicalDataDispatchOutcome::Dispatched(dispatched) => dispatched,
            PhysicalDataDispatchOutcome::Suspended(_)
            | PhysicalDataDispatchOutcome::NotStarted { .. }
            | PhysicalDataDispatchOutcome::Indeterminate(_) => {
                return Err(indeterminate(
                    attempt,
                    PhysicalMutationIndeterminateStage::DataDispatch,
                    1,
                ));
            }
        };
        attempt.enter(PhysicalMutationProgressPhase::DataSettlement);
        self.roots
            .mutations
            .reach_checkpoint(PhysicalMutationCheckpoint::DuringDataSettlement);
        let settled = match dispatched.settle_exact_effects() {
            PhysicalDataSettlementOutcome::Settled(settled) => settled,
            PhysicalDataSettlementOutcome::InspectionRequired { .. } => {
                return Err(indeterminate(
                    attempt,
                    PhysicalMutationIndeterminateStage::DataSettlement,
                    1,
                ));
            }
        };
        let settled = match crate::physical_runtime::DataSettledPhysicalMutationMembers::admit(
            basis,
            NonEmpty::new(settled, Vec::new()),
        ) {
            Ok(settled) => settled,
            Err(_) => {
                return Err(indeterminate(
                    attempt,
                    PhysicalMutationIndeterminateStage::DataSettlement,
                    1,
                ));
            }
        };
        self.roots
            .mutations
            .reach_checkpoint(PhysicalMutationCheckpoint::AfterDataSettlement);
        Ok(settled)
    }

    fn prepare_managed_root(
        &self,
        settled: DataSettledPhysicalMutationMembers,
        attempt: &PhysicalMutationAttempt,
    ) -> Result<RootPublicationPreparedPhysicalMutationMembers, PhysicalMutationTerminalFact> {
        attempt.enter(PhysicalMutationProgressPhase::RootPreparation);
        let prepared_root = match PhysicalRootPublicationPreparationOutcome::from_result(
            self.roots.prepare_settled_root_publication(settled),
        ) {
            PhysicalRootPublicationPreparationOutcome::Prepared(prepared) => prepared,
            PhysicalRootPublicationPreparationOutcome::NotStarted(failure) => {
                return Err(root_preparation_indeterminate(
                    attempt, failure.cause(),
                    crate::physical_runtime::PhysicalRootPreparationEffectPosture::NotStarted,
                ))
            }
            PhysicalRootPublicationPreparationOutcome::InspectionRequired(failure) => {
                return Err(root_preparation_indeterminate(
                    attempt, failure.cause(),
                    crate::physical_runtime::PhysicalRootPreparationEffectPosture::InspectionRequired,
                ))
            }
        };
        self.roots
            .mutations
            .reach_checkpoint(PhysicalMutationCheckpoint::DuringRootPublication);
        Ok(prepared_root)
    }

    fn replace_managed_root(
        &self,
        prepared_root: RootPublicationPreparedPhysicalMutationMembers,
        attempt: &PhysicalMutationAttempt,
    ) -> Result<RootReplacedPhysicalMutationMembers, PhysicalMutationTerminalFact> {
        attempt.enter(PhysicalMutationProgressPhase::RootReplacement);
        match self.replace_prepared_root(prepared_root) {
            PhysicalRootReplacementOutcome::Replaced(replaced) => {
                self.roots
                    .mutations
                    .reach_checkpoint(PhysicalMutationCheckpoint::AfterRootReplacement);
                Ok(replaced)
            }
            PhysicalRootReplacementOutcome::NotStarted(_)
            | PhysicalRootReplacementOutcome::InspectionRequired(_) => Err(indeterminate(
                attempt,
                PhysicalMutationIndeterminateStage::RootReplacement,
                1,
            )),
        }
    }

    fn synchronize_managed_root(
        &self,
        replaced: RootReplacedPhysicalMutationMembers,
        attempt: &PhysicalMutationAttempt,
    ) -> Result<RootNamespaceDurablePhysicalMutationMembers, PhysicalMutationTerminalFact> {
        attempt.enter(PhysicalMutationProgressPhase::RootNamespaceDurability);
        match self.synchronize_replaced_root_namespace(replaced) {
            PhysicalRootNamespaceDurabilityOutcome::Durable(durable) => Ok(durable),
            PhysicalRootNamespaceDurabilityOutcome::NotStarted(_)
            | PhysicalRootNamespaceDurabilityOutcome::InspectionRequired(_) => Err(indeterminate(
                attempt,
                PhysicalMutationIndeterminateStage::RootNamespaceDurability,
                2,
            )),
        }
    }

    fn advance_managed_root(
        &self,
        namespace_durable: RootNamespaceDurablePhysicalMutationMembers,
        attempt: &PhysicalMutationAttempt,
        pin: Option<&crate::physical_runtime::stability::durable_pins::SuccessorRootPin>,
    ) -> Result<Arc<CompletedPhysicalMutationFact>, PhysicalMutationTerminalFact> {
        attempt.enter(PhysicalMutationProgressPhase::CurrentRootAdvance);
        let completed = match self.advance_namespace_durable_root_with_pin(namespace_durable, pin) {
            PhysicalCurrentRootAdvanceOutcome::Advanced(completed) => completed,
            PhysicalCurrentRootAdvanceOutcome::InspectionRequired(_) => {
                return Err(indeterminate(
                    attempt,
                    PhysicalMutationIndeterminateStage::CurrentRootAdvance,
                    3,
                ));
            }
        };
        let member = completed
            .settled_members()
            .first()
            .expect("one-member managed group completes one exact member");
        debug_assert_eq!(member.mutation_identity(), attempt.identity());
        Ok(CompletedPhysicalMutationFact::from_root_member(
            member,
            attempt.fingerprint(),
            completed.current_root().generation(),
        ))
    }
}

fn one<T>(members: NonEmpty<T>) -> T {
    let mut members = members.into_vec().into_iter();
    let member = members
        .next()
        .expect("a managed physical mutation group is nonempty");
    debug_assert!(members.next().is_none());
    member
}

fn indeterminate(
    attempt: &PhysicalMutationAttempt,
    stage: PhysicalMutationIndeterminateStage,
    completed_effects: usize,
) -> PhysicalMutationTerminalFact {
    PhysicalMutationTerminalFact::Indeterminate(IndeterminatePhysicalMutation::possible_effect(
        attempt.identity(),
        attempt.idempotency_identity(),
        attempt.fingerprint(),
        stage,
        completed_effects,
    ))
}

fn root_preparation_indeterminate(
    attempt: &PhysicalMutationAttempt,
    cause: crate::physical_runtime::PhysicalRootPublicationPreparationFailureCause,
    posture: crate::physical_runtime::PhysicalRootPreparationEffectPosture,
) -> PhysicalMutationTerminalFact {
    PhysicalMutationTerminalFact::Indeterminate(
        IndeterminatePhysicalMutation::possible_effect(
            attempt.identity(),
            attempt.idempotency_identity(),
            attempt.fingerprint(),
            PhysicalMutationIndeterminateStage::RootPreparation,
            1,
        )
        .with_root_preparation_failure(cause, posture),
    )
}
