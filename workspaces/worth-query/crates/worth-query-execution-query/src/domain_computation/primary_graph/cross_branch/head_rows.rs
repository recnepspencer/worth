//! Maps a head's projected rows from its authoritative Relational truth: every
//! live head when a Home installs the projection, and later any retained head
//! a move selects that the projection has not mapped yet.
use super::rebuild::{rebuild_selection, Selection};
use std::collections::HashMap;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{
    AspectFieldLocator, AspectValue, AuthoritativeRecordAspectState,
    ContractValidatedAspectValueView, PartitionId,
};
use worth_query_declaration::facade::cross_branch_projection::{
    CrossBranchFieldDenial, CrossBranchFieldSource, CrossBranchInvariantRefusal,
    CrossBranchProjectionRow, CrossBranchRowFields, EntityId, WorthCrossBranchProjectionSpec,
};
use worth_relational::facade::branch::AdmittedRelationalBranchBasis;
use worth_relational::facade::change_source::WeakRelationalRuntimeHandle;
use worth_relational::facade::identity::KindId;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::storage::RecordLifecycleState;

/// The projected entity's installed fields by `(aspect, field)`.
pub type ProjectedFields = HashMap<(String, String), AspectFieldLocator>;

/// Maps every live projected row of the head `basis` admits. O(rows).
pub fn map_head<P: WorthCrossBranchProjectionSpec>(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    basis: &AdmittedRelationalBranchBasis,
    kind: KindId,
    fields: &ProjectedFields,
) -> Result<Selection<P>, CrossBranchInvariantRefusal> {
    let view = runtime
        .read_truth()
        .project_observation(&basis.observation())
        .map_err(|_| unreadable())?;
    let records = view
        .bounded_entities_of_kind(execution, kind, usize::MAX)
        .map_err(|_| unreadable())?
        .map_err(|_| unreadable())?;
    let mut rows = Vec::new();
    for record in records.records() {
        if record.lifecycle != RecordLifecycleState::Live {
            continue;
        }
        let source = RecordFields {
            state: record.authoritative_aspect_state.as_ref(),
            fields,
        };
        let row = P::Row::decode(&CrossBranchRowFields::new(&source)).map_err(|_| unreadable())?;
        let id = record.entity_id;
        let entity = EntityId::new(
            PartitionId(id.partition_value()),
            id.local_slot_value(),
            id.generation_value(),
        );
        rows.push((entity, row));
    }
    rebuild_selection::<P>(rows)
}

/// Maps heads the projection has not retained, through the Home's runtime
/// while the Home still holds it.
pub struct ProjectedHeadLoader {
    // Only read-only projections are opened, so an unwinding load cannot
    // leave the runtime observably changed.
    runtime: std::panic::AssertUnwindSafe<WeakRelationalRuntimeHandle>,
    kind: KindId,
    fields: ProjectedFields,
}

impl ProjectedHeadLoader {
    pub fn new(
        runtime: WeakRelationalRuntimeHandle,
        kind: KindId,
        fields: ProjectedFields,
    ) -> Self {
        Self {
            runtime: std::panic::AssertUnwindSafe(runtime),
            kind,
            fields,
        }
    }

    /// Maps on a scoped worker under an owner-local request: the admitting
    /// thread holds its own execution lease, and a move carries no request.
    pub(crate) fn load<P: WorthCrossBranchProjectionSpec>(
        &self,
        basis: &AdmittedRelationalBranchBasis,
    ) -> Result<Selection<P>, CrossBranchInvariantRefusal> {
        std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let runtime = self.runtime.upgrade().ok_or_else(unreadable)?;
                    let host = worth_execution::SerialRequest::from_memory(
                        worth_execution::SerialMemoryBudget::new(None),
                        worth_execution::CancellationToken::new(),
                        None,
                    );
                    let request = ExecutionRequest::serial(&host);
                    runtime.with_runtime(|runtime| {
                        map_head::<P>(runtime, &request, basis, self.kind, &self.fields)
                    })
                })
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        })
    }
}

impl std::fmt::Debug for ProjectedHeadLoader {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ProjectedHeadLoader")
            .finish_non_exhaustive()
    }
}

fn unreadable() -> CrossBranchInvariantRefusal {
    CrossBranchInvariantRefusal {
        code: "cross_branch_head_unreadable",
        detail: "a projected head's rows could not be read".to_owned(),
    }
}

struct RecordFields<'a> {
    state: Option<&'a AuthoritativeRecordAspectState>,
    fields: &'a ProjectedFields,
}

impl CrossBranchFieldSource for RecordFields<'_> {
    fn value(
        &self,
        aspect: &str,
        field: &str,
    ) -> Result<Option<AspectValue>, CrossBranchFieldDenial> {
        let locator = self
            .fields
            .get(&(aspect.to_owned(), field.to_owned()))
            .ok_or(CrossBranchFieldDenial::Unavailable(
                "undeclared projection field",
            ))?;
        let Some(value) = self
            .state
            .and_then(|state| state.get(locator.aspect().aspect_key()))
        else {
            return Ok(None);
        };
        Ok(match value.view() {
            ContractValidatedAspectValueView::Scalar(value) => Some(value.clone()),
            ContractValidatedAspectValueView::Struct(fields) => locator
                .field_path()
                .fields()
                .first()
                .and_then(|key| fields.get(key))
                .cloned(),
        })
    }
}
