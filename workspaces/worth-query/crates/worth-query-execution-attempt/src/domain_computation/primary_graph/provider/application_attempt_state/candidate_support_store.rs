//! Retain actual discovery evidence on its coupled root (a registered attempt
//! or a settlement), never admit from a descriptor.
use super::*;
use crate::domain_computation::primary_graph::provider::coupled_root::WorthQueryCoupledRoot;
use crate::domain_computation::primary_graph::provider::CandidateReadSupport;
use crate::domain_computation::provider_session::WorthQueryProviderSessionTerminalBinding;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind as Kind;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial as Denial;
use worth_relational::facade::identity::EntityId;
impl WorthQueryPrimaryGraphApplicationAttemptStore {
    pub(in crate::domain_computation::primary_graph) fn query_support_root(
        &mut self,
        root: &WorthQueryProviderSessionTerminalBinding,
    ) -> Result<&mut WorthQueryPrimaryGraphApplicationAttempt, Denial> {
        let key = WorthQueryApplicationAttemptLookupKey::from_identity(root.affinity_identity());
        let Some(WorthQueryApplicationAttemptEntry::Registered { state, .. }) =
            self.attempts.get_mut(&key)
        else {
            return Err(Denial::new(
                Kind::ForeignPhase,
                "required graph registered root",
            ));
        };
        if !state.attempt().affinity().same_session(root) {
            return Err(Denial::new(
                Kind::ForeignPhase,
                "required graph root affinity",
            ));
        }
        Ok(state.attempt_mut())
    }
}
impl super::super::WorthQueryPrimaryGraphProvider {
    pub fn retain_authored_prefix_after_own(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        root: &WorthQueryCoupledRoot,
        identity: worth_query_declaration::facade::application_operation::ApplicationEditStageIdentity,
        binding: &'static str,
        round: &worth_relational::facade::mvcc::RelationalAuthoredCoupledCandidate<'_>,
        pin: worth_relational::facade::runtime::RelationalPinnedRead<
            worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
        >,
        mut retain_alignment: impl FnMut(
            std::sync::Arc<crate::domain_computation::primary_graph::application_attempt::AppliedSourceAlignment>,
            &worth_relational::facade::runtime::RelationalPinnedRead<
                worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
            >,
        ),
    ) -> Result<(), Denial> {
        use crate::domain_computation::primary_graph::{
            application_attempt::WorthQueryApplicationObservedFact as ReadFact,
            source_facts::SourceFactsAllocation,
            WorthQueryPrimaryGraphApplicationDecisionFact as Fact,
        };
        // Only an authored attempt has a prefix; a settlement authors no stage.
        let root = root.require_application("a settlement root authors no stage")?;
        let mut attempts = self.attempts.lock().unwrap_or_else(|p| p.into_inner());
        let attempt = attempts.query_support_root(root)?;
        if !round.is_authored_prefix(pin.candidate_identity()) {
            return Err(Denial::new(Kind::ForeignPhase, "authored prefix round"));
        }
        SourceFactsAllocation::work(execution, attempt.facts().len() as u64)
            .map_err(|cause| Denial::relational_read_stopped(cause, "authored prefix decisions"))?;
        let alignments =
            attempt
                .facts()
                .values()
                .filter_map(|fact| {
                    let (Fact::Application { fact, .. }
                    | Fact::ApplicationObservedSource { fact, .. }) = fact
                    else {
                        return None;
                    };
                    match fact.as_ref() {
                        ReadFact::ManagedIndexSource { observation } => {
                            observation.applied_alignment().cloned()
                        }
                        _ => None,
                    }
                })
                .collect::<Vec<_>>();
        if alignments.iter().any(|alignment| {
            !alignment.can_replace_authored_prefix(round, pin.candidate_identity())
        }) {
            return Err(Denial::new(Kind::ForeignPhase, "authored prefix alignment"));
        }
        for alignment in alignments {
            let replaced = alignment.replace_authored_prefix(round, pin.candidate_identity());
            debug_assert!(replaced, "the live prefix round was preflighted");
            retain_alignment(alignment, &pin);
        }
        attempt.replace_authored_prefix_after_own(identity, binding, pin);
        Ok(())
    }
    pub fn retain_candidate_read_support(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        root: &WorthQueryCoupledRoot,
        source: EntityId,
        position: usize,
        owner: Option<(usize, bool)>,
        support: CandidateReadSupport,
    ) -> Result<(), Denial> {
        if self
            .publication_fault_control
            .take_query_support_memory_probe()
        {
            let reserved = execution
                .allocation_policy()
                .reserve_memory(u64::MAX)
                .map_err(|cause| Denial::allocation_denied(support.subject(), cause))?;
            drop(reserved);
        }
        self.with_root_support(root, |supports| {
            supports.retain(execution, source, position, owner, support)
        })
    }
    pub fn supersede_owned_candidate_support(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        root: &WorthQueryCoupledRoot,
        owner: usize,
        invalidator: usize,
    ) -> Result<(), Denial> {
        self.with_root_support(root, |supports| {
            supports.supersede_owned_candidate_support(execution, owner, invalidator)
        })
    }
    pub fn supersede_retained_parent(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        root: &WorthQueryCoupledRoot,
        read: crate::domain_computation::primary_graph::provider::ParentRead,
        invalidator: usize,
    ) -> Result<(), Denial> {
        self.with_root_support(root, |supports| {
            supports.supersede_retained_parent(execution, read, invalidator)
        })
    }
    pub fn verified_upstream_publication(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        root: &WorthQueryCoupledRoot,
        before: &crate::basis::WorthQueryProductBranchLease,
        reads: &[super::ParentRead],
        family: &str,
        scope: EntityId,
        pin: &worth_relational::facade::runtime::RelationalPinnedRead<
            worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
        >,
    ) -> Result<Option<worth_relational::facade::mvcc::RelationalRequiredOutputPublication>, Denial>
    {
        self.graph.with_runtime(execution, |runtime| {
            let snapshot = crate::domain_computation::primary_graph::exact_basis_access::open_exact_basis_snapshot(
                runtime, before.relational_basis(),
            ).map_err(|_| Denial::new(Kind::StorageUnavailable, "settled upstream publication"))?;
            let result = self.with_root_support(root, |supports| {
                supports.verified_publication(execution, runtime, &snapshot, reads, family, scope, pin)
            });
            crate::relational_snapshot_release::release_query_snapshot(runtime, &snapshot);
            result
        })
    }

    pub fn reset_candidate_read_support(&self, root: &WorthQueryCoupledRoot) -> Result<(), Denial> {
        self.with_root_support(root, |supports| {
            supports.reset();
            Ok(())
        })
    }
    /// Touch-filtered outgoing reclosure (PR C §4): the wave tasks whose
    /// outgoing support is equal at `current` keep it; the wave re-closes the
    /// rest.
    pub fn refresh_outgoing_read_support(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        root: &WorthQueryCoupledRoot,
        before: &crate::basis::WorthQueryProductBranchLease,
        current: &worth_relational::facade::runtime::RelationalPinnedRead<
            worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
        >,
    ) -> Result<Vec<usize>, Denial> {
        self.graph.with_runtime(execution, |runtime| {
            let snapshot = crate::domain_computation::primary_graph::exact_basis_access::open_exact_basis_snapshot(
                runtime,
                before.relational_basis(),
            )
            .map_err(|_| Denial::new(Kind::StorageUnavailable, "outgoing discovery support refresh"))?;
            let answer = self.with_root_support(root, |supports| {
                    supports.refresh_outgoing_read_support(execution, runtime, &snapshot, current)
                });
            crate::relational_snapshot_release::release_query_snapshot(runtime, &snapshot);
            answer
        })
    }
    /// Whether any selector's query support is live (#238).
    pub fn has_live_selection_support(&self, root: &WorthQueryCoupledRoot) -> Result<bool, Denial> {
        self.with_root_support(root, |supports| Ok(supports.has_live_selection_support()))
    }
    /// The wave tasks whose selector's support the append at `invalidator`
    /// changed (#238), compared from each support's own image to `current`.
    pub fn changed_selection_owners(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        root: &WorthQueryCoupledRoot,
        before: &crate::basis::WorthQueryProductBranchLease,
        current: &worth_relational::facade::runtime::RelationalPinnedRead<
            worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
        >,
        invalidator: usize,
        first_root: usize,
    ) -> Result<Vec<(usize, bool)>, Denial> {
        self.graph.with_runtime(execution, |runtime| {
            let snapshot = crate::domain_computation::primary_graph::exact_basis_access::open_exact_basis_snapshot(
                runtime,
                before.relational_basis(),
            )
            .map_err(|_| Denial::new(Kind::StorageUnavailable, "coupled selection qualification basis"))?;
            let answer = self.with_root_support(root, |supports| {
                    supports.changed_selection_owners(
                        execution, runtime, &snapshot, current, invalidator, first_root,
                    )
                });
            crate::relational_snapshot_release::release_query_snapshot(runtime, &snapshot);
            answer
        })
    }
    /// An authored stage appended at `at` ends earlier roots' selection
    /// windows there (#238).
    pub fn end_root_selections(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        root: &WorthQueryCoupledRoot,
        first_root: usize,
        at: usize,
    ) -> Result<(), Denial> {
        self.with_root_support(root, |supports| {
            supports.end_root_selections(execution, first_root, at)
        })
    }
    /// Requalify the verified parent the root retained as `read` (PR C R2):
    /// compare it exactly at `current` against the edit's C basis.
    #[allow(clippy::too_many_arguments)]
    pub fn requalify_retained_parent(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        root: &WorthQueryCoupledRoot,
        before: &crate::basis::WorthQueryProductBranchLease,
        read: crate::domain_computation::primary_graph::provider::ParentRead,
        current: &worth_relational::facade::runtime::RelationalPinnedRead<
            worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
        >,
        invalidator: usize,
        settles: impl Fn(&dyn crate::ports::CandidateReadSupportPort) -> bool,
    ) -> Result<
        crate::domain_computation::primary_graph::provider::RetainedReadRequalification,
        Denial,
    > {
        self.graph.with_runtime(execution, |runtime| {
            let snapshot = crate::domain_computation::primary_graph::exact_basis_access::open_exact_basis_snapshot(
                runtime,
                before.relational_basis(),
            )
            .map_err(|_| Denial::new(Kind::StorageUnavailable, "coupled qualification C basis"))?;
            let answer = self.with_root_support(root, |supports| {
                    supports.requalify_retained_parent(
                        execution,
                        runtime,
                        &snapshot,
                        read,
                        current,
                        invalidator,
                        settles,
                    )
                });
            crate::relational_snapshot_release::release_query_snapshot(runtime, &snapshot);
            answer
        })
    }
}
