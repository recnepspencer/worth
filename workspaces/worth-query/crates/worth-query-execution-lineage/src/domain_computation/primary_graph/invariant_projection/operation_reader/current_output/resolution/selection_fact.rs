//! Retain the answer at the same boundary as the projection's other source facts.
use std::sync::Arc;

use worth_relational::facade::mvcc::CompanionPreflightStop;

use super::*;
use crate::domain_computation::primary_graph::output_lineage::current_selection::{
    FamilySelectionAddress, ObservedCurrentOutput,
};

impl<Schema: ApplicationSchema, Operation, const MUTABLE: bool>
    WorthQueryApplicationOperationInvariantProjectionReader<'_, '_, Schema, Operation, MUTABLE>
{
    pub(super) fn retain_current_selection<Family, Producer>(
        &mut self,
        producer: &WorthQueryInvariantEntityIdentity<Schema, Producer>,
        answer: SelectionAnswer,
        frontier: Option<Arc<SelectedFamilyFrontier>>,
    ) -> Result<(), WorthQueryCurrentOutputDenial>
    where
        Family: WorthQueryProducerOutputFamily<Schema>,
    {
        let entity = producer.entity_id();
        let observation = ObservedCurrentOutput {
            address: FamilySelectionAddress {
                runtime: self.runtime_authority.as_u64(),
                schema: self.binding_identity.clone(),
                scope: worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding::from_entity(entity),
                family: Family::IDENTITY,
            },
            producer: entity,
            producer_kind: producer.kind,
            answer,
            frontier,
        };
        self.reader
            .dependent_source_facts
            .capture(
                WorthQueryApplicationObservedFact::CurrentOutput {
                    observation: Arc::new(observation),
                },
                self.reader.retention_control,
            )
            .map_err(|_| {
                self.reader.retention_exhausted = true;
                WorthQueryCurrentOutputDenial::new(
                    WorthQueryCurrentOutputDenialKind::OutputUnavailable,
                    Family::IDENTITY,
                )
            })
    }

    pub(super) fn current_selection_stop(
        &mut self,
        stop: CompanionPreflightStop,
        family: &str,
    ) -> WorthQueryCurrentOutputDenial {
        match stop {
            CompanionPreflightStop::Execution(cause) => WorthQueryCurrentOutputDenial::new(
                WorthQueryCurrentOutputDenialKind::ExecutionRequest(cause),
                family,
            ),
            _ => WorthQueryCurrentOutputDenial::new(
                WorthQueryCurrentOutputDenialKind::OutputUnavailable,
                family,
            ),
        }
    }
}
