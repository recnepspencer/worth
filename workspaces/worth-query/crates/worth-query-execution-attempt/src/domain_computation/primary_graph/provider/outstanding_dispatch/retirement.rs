//! Durable handoff retains original source guards through every refused close.
use super::*;
use crate::domain_computation::application_aftermath::dispatch_journal::QueryDispatchCloseCustody;
use crate::domain_computation::primary_graph::provider::home_retirement_denial::WorthQueryAttemptHomeRetirementDenial as Denial;
use crate::domain_computation::primary_graph::{
    application_runtime::inbound_publication::InstalledTransportCloseCustody,
    WorthQueryHomeRetirementOwner as Owner, WorthQueryOperationHomeRetirementProgress as Progress,
};
use worth_query_execution_lineage::facade::ports::CommittedProductPublicationInternalPort as _;

impl OutstandingDispatchOwner {
    pub(in crate::domain_computation::primary_graph::provider) fn has_branch_obligation(
        &self,
        incarnation: ProductBranchIncarnation,
    ) -> bool {
        self.entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .by_branch
            .contains_key(&incarnation)
    }

    /// The dispatches still outstanding on one branch occurrence, in
    /// correlation order.
    pub(in crate::domain_computation::primary_graph::provider) fn branch_correlations(
        &self,
        incarnation: ProductBranchIncarnation,
    ) -> Vec<ExternalEffectCorrelationIdentity> {
        let entries = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !entries.by_branch.contains_key(&incarnation) {
            return Vec::new();
        }
        entries
            .by_correlation
            .iter()
            .filter(|(_, entry)| entry.incarnation == incarnation)
            .map(|(correlation, _)| *correlation)
            .chain(
                entries
                    .scoped_transport
                    .iter()
                    .filter_map(|(correlation, entry)| {
                        (entry.branch == incarnation).then_some(*correlation)
                    }),
            )
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    pub fn protect_for_durable_close(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        custody: &worth_runtime_world::facade::RuntimeWorldHistoryCustodyPort,
    ) -> Result<(), Denial> {
        let mut entries = self
            .entries
            .try_lock()
            .map_err(|_| Denial::Busy(Owner::GraphProvider))?;
        for entry in entries.by_correlation.values_mut() {
            request.consult().map_err(Denial::Execution)?;
            if let Some(OutstandingDispatchOriginal::Performed(publication)) = &entry.original {
                let protection = custody
                    .protect_performed_publication(publication.composite_commit())
                    .map_err(|_| Denial::Busy(Owner::PublicationReceipts))?;
                // Capture the real source guard before releasing any duplicate receipt.
                entry.original = Some(OutstandingDispatchOriginal::Protected {
                    description: publication.descriptive(),
                    _protection: protection,
                });
            }
        }
        Ok(())
    }

    pub fn preflight_home_retirement(
        &self,
        custody: &QueryDispatchCloseCustody,
        transport: &InstalledTransportCloseCustody,
    ) -> Result<(), Denial> {
        let entries = self
            .entries
            .try_lock()
            .map_err(|_| Denial::Busy(Owner::GraphProvider))?;
        if entries.by_correlation.is_empty() && entries.scoped_transport.is_empty() {
            return Ok(());
        }
        match custody {
            QueryDispatchCloseCustody::ProcessLocal => Err(Denial::Busy(Owner::GraphProvider)),
            QueryDispatchCloseCustody::Durable(_) => {
                if entries
                    .scoped_transport
                    .values()
                    .any(|entry| entry.in_flight)
                {
                    return Err(Denial::Busy(Owner::GraphProvider));
                }
                for (correlation, entry) in &entries.by_correlation {
                    if entry.commit.is_none()
                        || entry.original.is_none()
                        || entry.in_flight > u64::from(transport.covers(correlation))
                    {
                        return Err(Denial::Busy(Owner::GraphProvider));
                    }
                }
                Ok(())
            }
        }
    }

    pub fn advance_source_retirement(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Progress, Denial> {
        request.consult().map_err(Denial::Execution)?;
        let mut entries = self
            .entries
            .try_lock()
            .map_err(|_| Denial::Busy(Owner::GraphProvider))?;
        let Some((_, entry)) = entries.by_correlation.pop_first() else {
            return Ok(match entries.scoped_transport.pop_first() {
                Some((_, transport)) => {
                    decrement(&mut entries.by_branch, &transport.branch);
                    Progress::Advanced
                }
                None => Progress::Complete,
            });
        };
        assert_eq!(
            entry.in_flight, 0,
            "transport leases transfer before source retirement"
        );
        decrement(&mut entries.counts, &entry.contract);
        decrement(&mut entries.by_branch, &entry.incarnation);
        Ok(Progress::Advanced)
    }
}

impl super::super::WorthQueryPrimaryGraphProvider {
    pub fn protect_dispatch_originals_for_close(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        custody: &worth_runtime_world::facade::RuntimeWorldHistoryCustodyPort,
    ) -> Result<(), Denial> {
        self.outstanding_dispatch
            .protect_for_durable_close(request, custody)
    }
}
