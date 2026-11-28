//! Forward the original Source budget and preserve Query's refusal causes.
use super::*;
use worth_execution::ExecutionOrderedMapDenial;
use worth_relational::facade::indexes::OccurrenceCompletenessDenial;

impl From<OccurrenceCompletenessDenial> for MaterialDenial {
    fn from(cause: OccurrenceCompletenessDenial) -> Self {
        match cause {
            OccurrenceCompletenessDenial::MissingChangedRecords => {
                ManagedIndexSourcePreparationDenial::RootUnavailable
            }
            OccurrenceCompletenessDenial::MissingOccurrence(_) => {
                ManagedIndexSourcePreparationDenial::IncompletePreparation
            }
        }
        .into()
    }
}

impl PersistentSourceRows {
    pub(super) fn check_complete_inputs(
        &self,
        changed_rows: impl IntoIterator<Item = EntityId>,
        changed_records: Option<&[EntityId]>,
        changed_keys: &BTreeSet<EntityId>,
        scope: &ManagedIndexSourceScope<'_>,
    ) -> Result<(), MaterialDenial> {
        let budget = scope.read_budget();
        self.dependencies.check_complete_inputs(
            changed_rows,
            changed_records,
            |row| self.entries.contains_key(&row),
            changed_keys,
            |work| {
                budget
                    .checkpoint(work)
                    .map_err(|cause| DerivedRelationReadDenial::Structural(cause).into())
            },
        )
    }
}

pub fn ordered_denial(
    execution: &ExecutionRequest<'_, '_>,
    cause: ExecutionOrderedMapDenial,
) -> MaterialDenial {
    match cause {
        ExecutionOrderedMapDenial::Request(cause) => MaterialDenial::Storage(cause.into()),
        ExecutionOrderedMapDenial::CapacityOverflow => {
            MaterialDenial::Storage(RelationalExecutionDenialCause::ChargedBytesOverflow)
        }
        ExecutionOrderedMapDenial::Allocation(cause) => {
            MaterialDenial::Native(super::super::failure::retain_failure(execution, cause))
        }
    }
}
