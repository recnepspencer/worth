use super::super::ResourceRuntimeState;
use super::compaction::LifecycleCompactionCounts;
use crate::data::resource::{
    ResourceLifecycleClass, ResourceRequestId, ResourceRetentionCompactionBudget,
    ResourceRetryDecisionClass,
};

const DEFAULT_TAIL_LIMIT: u32 = 256;

impl ResourceRuntimeState {
    pub(in crate::logic::transaction::runtime) fn install_automatic_retention(
        &mut self,
        budget: ResourceRetentionCompactionBudget,
    ) {
        self.automatic_retention = Some(
            budget
                .with_retained_lifecycle_history_limit(
                    budget
                        .retained_lifecycle_history_limit()
                        .unwrap_or(DEFAULT_TAIL_LIMIT),
                )
                .with_retained_denied_completion_limit(
                    budget
                        .retained_denied_completion_limit()
                        .unwrap_or(DEFAULT_TAIL_LIMIT),
                )
                .with_retained_retry_lineage_limit(
                    budget
                        .retained_retry_lineage_limit()
                        .unwrap_or(DEFAULT_TAIL_LIMIT),
                )
                .with_pruned_availability_limits(
                    budget
                        .pruned_lifecycle_availability_limit()
                        .unwrap_or(DEFAULT_TAIL_LIMIT),
                    budget
                        .pruned_denied_availability_limit()
                        .unwrap_or(DEFAULT_TAIL_LIMIT),
                    budget
                        .pruned_retry_availability_limit()
                        .unwrap_or(DEFAULT_TAIL_LIMIT),
                ),
        );
    }

    pub(in crate::logic::transaction::runtime) fn disable_automatic_retention(&mut self) {
        self.automatic_retention = None;
    }

    /// Keep the newest terminal transition available for immediate lifecycle
    /// follow-up. Pending retries and queued occurrences retain their custody.
    pub(in crate::logic::transaction::runtime::state::resource) fn compact_automatic_lifecycle_tail(
        &mut self,
        newest: Option<ResourceRequestId>,
    ) {
        let Some(budget) = self.automatic_retention else {
            return;
        };
        let limit = budget
            .retained_lifecycle_history_limit()
            .expect("installed limit");
        let overflow = self
            .terminal_in_flight_by_request
            .len()
            .saturating_sub(limit.max(1) as usize);
        let selected = self.select_compaction_candidates(overflow, |request, descriptor| {
            Some(request.handle().request_id()) != newest
                && !(request.lifecycle() == ResourceLifecycleClass::TimedOut
                    && descriptor.retry_decision_plan().class()
                        != ResourceRetryDecisionClass::Disabled
                    && self
                        .current_lifecycle_summary(request.node())
                        .is_some_and(|summary| {
                            summary.lifecycle_ordinal() == request.lifecycle_ordinal()
                        }))
        });
        let mut counts = LifecycleCompactionCounts::default();
        self.compact_selected_terminal_records(&selected, &mut counts);
        self.apply_retained_history_limit(Some(limit), &mut counts);
        self.expire_pruned_availability(budget);
    }

    pub(in crate::logic::transaction::runtime::state::resource) fn compact_automatic_denial_tail(
        &mut self,
        telemetry: Option<&mut crate::data::telemetry::ResourceTelemetry>,
    ) {
        let Some(budget) = self.automatic_retention else {
            return;
        };
        self.apply_denied_completion_limit(
            budget.retained_denied_completion_limit(),
            &mut LifecycleCompactionCounts::default(),
        );
        self.expire_pruned_availability(budget);
        if let Some(telemetry) = telemetry {
            telemetry.resource_retained_denied_completion_count =
                self.denied_completions.len() as u64;
        }
    }

    pub(in crate::logic::transaction::runtime::state::resource) fn compact_automatic_retry_tail(
        &mut self,
    ) {
        let Some(budget) = self.automatic_retention else {
            return;
        };
        self.apply_retry_lineage_limit(
            budget.retained_retry_lineage_limit(),
            &mut LifecycleCompactionCounts::default(),
        );
        self.compact_automatic_lifecycle_tail(None);
    }
}
