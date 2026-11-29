//! Exact revision evidence from the entity already selected for projection.
use crate::execution::denial_cause::RelationalExecutionDenialCause as Cause;
use crate::identity::data::VersionId;
use crate::runtime::state::subsystems::services::symbol_table::RuntimeSymbolTable;
use crate::storage::{
    data::{RelationalFieldPresence, RelationalFieldRevision},
    substrate::FieldRevisions,
};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{AspectKey, FieldKey};
use worth_relational_contracts::internal_port::visibility::materialization::read_records::projection::projection_records::field_observation::EntityProjectedRevisionSource;

#[derive(Debug)]
pub(super) struct SelectedEntityRevisions<'a> {
    pub(super) symbols: &'a RuntimeSymbolTable,
    pub(super) revisions: Option<&'a FieldRevisions>,
    pub(super) created: VersionId,
}

impl EntityProjectedRevisionSource for SelectedEntityRevisions<'_> {
    fn revision(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        aspect: &AspectKey,
        field: &FieldKey,
    ) -> Result<Option<RelationalFieldRevision>, Cause> {
        crate::execution::request_custody::check_request(execution)?;
        let Some(revisions) = self.revisions else {
            return Ok(None);
        };
        worth_relational_contracts::internal_port::query::data::collection_read_observation::record(
            |work| work.projected_revisions += 1,
        );
        let units = u64::try_from(aspect.as_str().len())
            .ok()
            .zip(u64::try_from(field.as_str().len()).ok())
            .and_then(|(aspect, field)| aspect.checked_add(field))
            .and_then(|units| units.checked_add(3))
            .ok_or(Cause::WorkCounterOverflow)?;
        let navigation = super::super::field_revisions::btree_navigation_work(revisions.len());
        super::super::super::read_work::metered(
            execution,
            |context| {
                context.checkpoint(
                    units
                        .checked_add(navigation)
                        .ok_or(worth_execution::MapKernelStop::WorkCounterOverflow)?,
                )?;
                let (aspect, field) = self.symbols.with_read(|symbols| {
                    (
                        symbols.symbol(aspect.as_str()),
                        symbols.symbol(field.as_str()),
                    )
                });
                let revision = aspect
                    .zip(field)
                    .and_then(|key| revisions.get(&key))
                    .copied();
                Ok::<_, worth_execution::MapKernelStop>(Some(revision.unwrap_or(
                    RelationalFieldRevision::new(self.created, RelationalFieldPresence::Absent),
                )))
            },
            |_| 0,
        )?
        .map_err(crate::execution::denial::kernel_stop)
    }
}
