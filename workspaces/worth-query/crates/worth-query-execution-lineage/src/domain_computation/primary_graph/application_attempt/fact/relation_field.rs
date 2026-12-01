//! Exact revision support for one live relation payload field.
use super::WorthQueryApplicationObservedRelation;
use worth_execution::{ExecutionRequest, MapKernelStop};
use worth_foundational::facade::{AspectFieldLocator, LocatorAuthority};
use worth_relational::facade::{
    identity::KindId,
    runtime::{
        RelationalBorrowedRecordReadDenial, RelationalFieldRevision, VisibilityProjectionView,
    },
    storage::RecordLifecycleState,
    transactions::RelationalExecutionDenialCause as Cause,
};

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct RelationFieldRead {
    pub relation: String,
    pub edge: WorthQueryApplicationObservedRelation,
    pub locator: AspectFieldLocator,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RelationFieldRevision {
    pub kind: KindId,
    pub edge: WorthQueryApplicationObservedRelation,
    pub locator: AspectFieldLocator,
    pub revision: Option<RelationalFieldRevision>,
}

impl RelationFieldRevision {
    pub fn observe(
        execution: &ExecutionRequest<'_, '_>,
        view: &VisibilityProjectionView,
        kind: KindId,
        edge: WorthQueryApplicationObservedRelation,
        locator: &AspectFieldLocator,
    ) -> Result<Option<Self>, Cause> {
        let work = view
            .exact_relation_metadata_read_work_bound()
            .ok_or(Cause::ContentInconsistency)?;
        let (live, _) = execution
            .run_native_with_checkpoint(|control| {
                if control.has_accounting() {
                    control.checkpoint(work)?;
                } else {
                    control.poll()?;
                }
                Ok::<_, MapKernelStop>(
                    view.read_exact_relation_metadata(execution, edge.relation_id),
                )
            })
            .map_err(Cause::from)?;
        let live = live
            .map_err(Cause::from)?
            .map_err(|denial| match denial {
                RelationalBorrowedRecordReadDenial::Execution(cause) => cause,
                RelationalBorrowedRecordReadDenial::ExactBasisRequired => {
                    Cause::ContentInconsistency
                }
            })?
            .is_some_and(|record| {
                record.relation_id == edge.relation_id
                    && record.kind_id == kind
                    && record.lifecycle == RecordLifecycleState::Live
                    && record.source == edge.from
                    && record.target == edge.to
            });
        if !live {
            return Ok(None);
        }
        let authoritative = AspectFieldLocator::new(
            LocatorAuthority::Authoritative,
            locator.aspect().aspect_key().clone(),
            locator.field_path().clone(),
        );
        let revision = view.relation_field_revision(execution, edge.relation_id, &authoritative)?;
        Ok(Some(Self {
            kind,
            edge,
            locator: locator.clone(),
            revision,
        }))
    }

    pub fn remains_equal(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        view: &VisibilityProjectionView,
    ) -> Result<bool, Cause> {
        Ok(
            Self::observe(execution, view, self.kind, self.edge, &self.locator)?.as_ref()
                == Some(self),
        )
    }

    pub fn write_locator(&self, output: &mut dyn std::fmt::Write) -> std::fmt::Result {
        let id = self.edge.relation_id;
        let [field] = self.locator.field_path().fields() else {
            return Err(std::fmt::Error);
        };
        let aspect = self.locator.aspect().aspect_key().as_str();
        let field = field.as_str();
        write!(
            output,
            "application-relation-field:{}:{}:{}:{}:{aspect}{field}",
            id.partition_value(),
            id.local_slot_value(),
            id.generation_value(),
            aspect.len(),
        )
    }
}
