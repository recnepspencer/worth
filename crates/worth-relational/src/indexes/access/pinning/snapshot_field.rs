//! Snapshot input resolves and pins before entering immutable field collection.
use worth_relational_publication::internal_port::visibility::materialization::read_records::reader::pinned_read::index_lookups::RelationalPinnedReadOwnerPort as _;
use super::IndexAccess;
use crate::indexes::data::{
    BoundedEntityFieldLookupDenial, BoundedEntityFieldLookupDenialKind,
    BoundedEntityFieldLookupOutcome, BoundedEntityFieldLookupRequest, BoundedIndexParityMode,
};
use worth_relational_branch::internal_port::indexes::data::bounded_entity_field_lookup::BoundedEntityFieldLookupDenialOwnerPort as _;
impl IndexAccess<'_> {
    pub(in crate::indexes::access) fn lookup_snapshot(
        &self,
        request: BoundedEntityFieldLookupRequest,
        parity_mode: BoundedIndexParityMode,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<BoundedEntityFieldLookupOutcome, BoundedEntityFieldLookupDenial> {
        self.execute_snapshot_field_lookup_retaining_pin(request, parity_mode, execution)
            .map(|(outcome, _pin)| outcome)
    }

    /// Execute the canonical lookup and lend its selected Native custody to a
    /// later stage of this read operation.
    pub fn execute_snapshot_field_lookup_retaining_pin(
        &self,
        request: BoundedEntityFieldLookupRequest,
        parity_mode: BoundedIndexParityMode,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<
        (
            BoundedEntityFieldLookupOutcome,
            crate::runtime::RelationalPinnedRead,
        ),
        BoundedEntityFieldLookupDenial,
    > {
        crate::execution::check_request(execution).map_err(|cause| {
            BoundedEntityFieldLookupDenial::new(
                BoundedEntityFieldLookupDenialKind::Execution(cause),
                request.index_id(),
            )
        })?;
        self.runtime
            .performance_access()
            .count_query_index_attempt();
        let pinned = self
            .runtime
            .read_truth()
            .pin_read_capability(request.snapshot(), &[request.index_id()], execution)
            .map_err(|stop| {
                use crate::runtime::RelationalPinnedReadAdmissionDenial as Pin;
                let kind = match stop {
                    Pin::SnapshotUnavailable => {
                        BoundedEntityFieldLookupDenialKind::SnapshotUnavailable
                    }
                    Pin::IndexNotInstalled(_) => {
                        BoundedEntityFieldLookupDenialKind::IndexNotInstalled
                    }
                    Pin::Request(stop) => BoundedEntityFieldLookupDenialKind::Execution(stop),
                };
                BoundedEntityFieldLookupDenial::new(kind, request.index_id())
            })?;
        let outcome = pinned.lookup_pinned_entity_field(request, parity_mode, execution)?;
        Ok((outcome, pinned))
    }
}
