//! Fresh owner admission for live and recorded history coordinates.
use super::*;
use worth_foundational::facade::RecordedCommitIdentity;

impl<'application, 'principal, 'scope, Schema: ApplicationSchema>
    WorthQueryApplicationRequest<'application, 'principal, 'scope, Schema>
{
    /// Selects the exact committed product occurrence identified by a receipt.
    pub fn at_commit(
        &self,
        phase: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<
            '_,
        >,
        commit: &worth_query_execution::facade::primary_graph::WorthQueryApplicationCommitReceipt,
        maximum_history_work: Option<std::num::NonZeroUsize>,
    ) -> Result<
        WorthQueryApplicationRetainedRequest<'application, 'principal, 'scope, Schema>,
        WorthQueryApplicationHistorySelectionDenial,
    > {
        self.at_selected_commit(
            phase,
            commit.committed_product_publication().composite_commit(),
            maximum_history_work,
        )
    }

    /// Resolve a recorded coordinate in the branch's history. The coordinate
    /// grants no branch admission or publication authority.
    pub fn at_recorded_commit(
        &self,
        phase: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<
            '_,
        >,
        commit: impl Into<RecordedCommitIdentity>,
        maximum_history_work: Option<std::num::NonZeroUsize>,
    ) -> Result<
        WorthQueryApplicationRetainedRequest<'application, 'principal, 'scope, Schema>,
        WorthQueryApplicationHistorySelectionDenial,
    > {
        let commit = commit.into();
        self.select_commit_matching(phase, maximum_history_work, |selected| {
            RecordedCommitIdentity::from(*selected) == commit
        })
    }

    /// Resolve original receipt data through this freshly admitted owner's history.
    /// Descriptive coordinates cannot create an observation or revive retired history.
    pub fn at_original_receipt(
        &self,
        phase: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<
            '_,
        >,
        receipt: &worth_query_execution::facade::primary_graph::WorthQueryRecoveredApplicationCommitReceipt,
        maximum_history_work: Option<std::num::NonZeroUsize>,
    ) -> Result<
        WorthQueryApplicationRetainedRequest<'application, 'principal, 'scope, Schema>,
        WorthQueryApplicationHistorySelectionDenial,
    > {
        use worth_query_execution::facade::primary_graph::WorthQueryOriginalReceiptSelectionDenial as Selection;
        use worth_runtime_world::facade::{
            CompositeAncestorSelectionDenial as History,
            ProductBranchAncestorSelectionDenial as World, RuntimeWorldServiceDenial as Service,
        };
        use WorthQueryApplicationHistorySelectionDenial as Denial;
        let observation = self
            .application
            .select_original_receipt_observation(phase, self.branch, receipt, maximum_history_work)
            .map_err(|denial| match denial {
                Selection::Product(cause) => Denial::ProductSelection(cause),
                Selection::Ancestry(Service::Denied(World::History(
                    History::SourceUnavailable
                    | History::TargetUnavailable
                    | History::NotAncestor
                    | History::SelectionLimitReached
                    | History::RetiredHistoryGap,
                ))) => Denial::CommitUnavailable,
                Selection::Ancestry(cause) => Denial::OriginalPublicationAncestry(cause),
            })?;
        Ok(WorthQueryApplicationRetainedRequest {
            application: self.application,
            principal: self.principal,
            scope: self.scope,
            branch: self.branch,
            observation,
        })
    }

    /// Selects the exact product occurrence that issued an approved elevation.
    pub fn at_approved_elevation(
        &self,
        phase: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<
            '_,
        >,
        approved: &worth_query_execution::facade::primary_graph::WorthQueryApprovedElevation,
        maximum_history_work: Option<std::num::NonZeroUsize>,
    ) -> Result<
        WorthQueryApplicationRetainedRequest<'application, 'principal, 'scope, Schema>,
        WorthQueryApplicationHistorySelectionDenial,
    > {
        self.at_selected_commit(
            phase,
            approved.approval_product_publication().composite_commit(),
            maximum_history_work,
        )
    }

    fn at_selected_commit(
        &self,
        phase: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<
            '_,
        >,
        selected_commit: &worth_runtime_world::facade::CompositeCommitIdentity,
        maximum_history_work: Option<std::num::NonZeroUsize>,
    ) -> Result<
        WorthQueryApplicationRetainedRequest<'application, 'principal, 'scope, Schema>,
        WorthQueryApplicationHistorySelectionDenial,
    > {
        self.select_commit_matching(phase, maximum_history_work, |selected| {
            selected == selected_commit
        })
    }

    fn select_commit_matching(
        &self,
        phase: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<
            '_,
        >,
        maximum_history_work: Option<std::num::NonZeroUsize>,
        matches: impl Fn(&worth_runtime_world::facade::CompositeCommitIdentity) -> bool,
    ) -> Result<
        WorthQueryApplicationRetainedRequest<'application, 'principal, 'scope, Schema>,
        WorthQueryApplicationHistorySelectionDenial,
    > {
        let history = self
            .application
            .branches()
            .history(phase, self.branch, maximum_history_work)
            .map_err(WorthQueryApplicationHistorySelectionDenial::ProductSelection)?;
        let entry = history
            .entries()
            .find(|entry| matches(entry.selected_commit()))
            .ok_or(WorthQueryApplicationHistorySelectionDenial::CommitUnavailable)?;
        let selected = history
            .select(phase, &entry)
            .map_err(WorthQueryApplicationHistorySelectionDenial::ProductSelection)?;
        Ok(WorthQueryApplicationRetainedRequest {
            application: self.application,
            principal: self.principal,
            scope: self.scope,
            branch: self.branch,
            observation: selected.retain_application_read(),
        })
    }
}
