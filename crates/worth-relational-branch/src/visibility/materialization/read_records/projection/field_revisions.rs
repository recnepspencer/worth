use worth_foundational::facade::AspectFieldLocator;

use crate::identity::data::{EntityId, RelationId};
use crate::storage::data::RelationalFieldRevision;

use super::VisibilityProjectionView;

#[path = "field_revisions/admitted_entity.rs"]
pub mod admitted_entity;
pub(super) use admitted_entity::btree_navigation_work;
#[path = "field_revisions/relation_revision.rs"]
pub mod relation_revision;

impl VisibilityProjectionView {
    /// Native field status and revision at an exact immutable root. `None`
    /// means unavailable provenance; it never means an absent field. Current
    /// checkpoint images retain native revisions, including absent revisions.
    pub fn entity_field_revision(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        entity: EntityId,
        locator: &AspectFieldLocator,
    ) -> Result<
        Option<RelationalFieldRevision>,
        crate::execution::denial_cause::RelationalExecutionDenialCause,
    > {
        self.entity_field_revisions(execution, entity, [locator])
            .map(|revisions| revisions.map(|[revision]| revision))
    }

    /// Read a fixed set of fields on one exact entity in one request stage.
    /// Each probe admits its work before reading. The first unavailable
    /// revision ends the read without inspecting the remaining locators.
    pub fn entity_field_revisions<const N: usize>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        entity: EntityId,
        locators: [&AspectFieldLocator; N],
    ) -> Result<
        Option<[RelationalFieldRevision; N]>,
        crate::execution::denial_cause::RelationalExecutionDenialCause,
    > {
        super::super::read_work::metered(
            execution,
            |context| {
                let mut revisions = [None; N];
                let selected = if N == 0 {
                    None
                } else {
                    self.select_entity_revision_record(execution, entity)?
                };
                for (revision, locator) in revisions.iter_mut().zip(locators) {
                    worth_relational_contracts::internal_port::query::data::collection_read_observation::record(
                        |work| {
                            if work.projected_revisions != 0 {
                                work.detached_revisions_after_projection += 1;
                            }
                        },
                    );
                    let value = self
                        .read_entity_field_revision_admitted(
                            execution,
                            entity,
                            selected.as_ref(),
                            locator,
                            |units| context.checkpoint(units),
                        )?
                        .map_err(crate::execution::denial::kernel_stop)?;
                    let Some(value) = value else {
                        return Ok(None);
                    };
                    *revision = Some(value);
                }
                Ok(Some(revisions.map(|revision| {
                    revision.expect("each field revision was observed")
                })))
            },
            |_| 0,
        )?
    }

    pub fn relation_field_revision(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        relation: RelationId,
        locator: &AspectFieldLocator,
    ) -> Result<
        Option<RelationalFieldRevision>,
        crate::execution::denial_cause::RelationalExecutionDenialCause,
    > {
        crate::execution::request_custody::check_request(execution)?;
        if !self.is_exact_basis() {
            return Ok(None);
        }
        let Some(lease) = self.demand_exact_record_lazy(
            execution,
            relation.partition_id,
            crate::storage::residency::RegionRecordLocus::relation(relation),
        )?
        else {
            return Ok(None);
        };
        let Some(partition) = lease.head_view() else {
            return Ok(None);
        };
        super::super::read_work::metered(
            execution,
            |context| {
                self.read_relation_field_revision_funded(partition, relation, locator, |units| {
                    context.checkpoint(units)
                })
            },
            |_| 0,
        )?
        .map_err(crate::execution::denial::kernel_stop)
    }
}
