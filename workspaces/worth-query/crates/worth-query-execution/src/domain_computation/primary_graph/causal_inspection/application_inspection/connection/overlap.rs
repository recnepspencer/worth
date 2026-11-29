//! Physical field revisions and declared roles, never equal business values.
use super::*;
use crate::domain_computation::primary_graph::{
    admitted_capture::checkpoint, causal_inspection::WorthQueryApplicationQueryObservation,
    schema_layout::InstalledFieldCoordinate, WorthQueryApplicationObservedFact as Fact,
    WorthQueryApplicationOutputPosture, WorthQueryPrimaryGraphLayout,
};
use worth_execution::MapKernelContext;
use worth_query_execution_query::facade::ports::ApplicationQueryObservationInternalPort as _;
mod input;
mod output;
mod performed_input;
use performed_input::PerformedInput;
use worth_foundational::facade::AspectFieldLocator;
use worth_relational::facade::{
    identity::{EntityId, KindId},
    runtime::RelationalFieldRevision,
};

type Denial = WorthQueryProducerConnectionDenial;
type Stop = MapKernelFailure<ConnectionRefusal>;
pub(super) struct ObservationConnection<'a, 'governance, 'request, 'authority> {
    pub(super) execution: ExecutionRequest<'request, 'authority>,
    pub(super) original: &'a WorthQueryApplicationQueryObservation,
    pub(super) diagnostic: &'a DiagnosticComparisonAdmission<'governance>,
    pub(super) layout: &'a WorthQueryPrimaryGraphLayout,
    pub(super) contracts:
        &'a worth_query_installation::facade::WorthQueryInstalledApplicationSchemaContractCatalog,
}
type FieldKey<'a> = (EntityId, &'a str, &'a str);

struct ObservedField<'a> {
    key: (FieldKey<'a>, RelationalFieldRevision),
    owner: &'a str,
    coordinate: InstalledFieldCoordinate<'a>,
}

impl ObservationConnection<'_, '_, '_, '_> {
    /// Indexed by full entity generation, field locus and Native revision.
    /// The join is O((inputs + footprints) log(inputs + footprints)) apart
    /// from resolving installed loci and interpreting canonical patches.
    pub(super) fn require_input(
        &self,
        context: &mut MapKernelContext<'_, '_>,
        source: &WorthQueryApplicationCommittedChanges,
        inputs: &FactPayload,
    ) -> Result<(), Stop> {
        if inputs.is_empty() {
            return Err(MapKernelFailure::Domain(
                Denial::SourceInputUnconnected.into(),
            ));
        }
        let mut rows = self.original.source().original_row_footprints();
        let capacity = rows
            .try_fold(0usize, |count, row| {
                checkpoint(context, 1)?;
                count.checked_add(row.aspects.len()).ok_or(overflow())
            })
            .map_err(MapKernelFailure::Stop)?;
        let (_observed_memory, mut observed) = self.reserve_index(context, capacity)?;
        for row in self
            .original
            .source()
            .original_row_footprints()
            .filter(|row| row.complete)
        {
            for field in &row.aspects {
                checkpoint(context, 1).map_err(MapKernelFailure::Stop)?;
                let Some(revision) = field.native_revision else {
                    continue;
                };
                if revision.version() != source.commit_reference().version_id
                    || !self.projected(
                        &field.entity_name,
                        field.aspect.as_str(),
                        field.field.as_str(),
                    )
                {
                    continue;
                }
                let coordinate = self
                    .layout
                    .resolve_declared_field_coordinate(
                        self.contracts,
                        &field.entity_name,
                        &field.aspect,
                        &field.field,
                        |work| checkpoint(context, work),
                    )
                    .map_err(MapKernelFailure::Stop)?;
                let Some(coordinate) = coordinate else {
                    continue;
                };
                if coordinate.contract_revision() == field.contract_revision {
                    observed.push(ObservedField {
                        key: (
                            (field.entity, field.aspect.as_str(), field.field.as_str()),
                            revision,
                        ),
                        owner: &field.entity_name,
                        coordinate,
                    });
                }
            }
        }
        admit_sort(context, observed.len())?;
        observed.sort_unstable_by_key(|entry| entry.key);
        observed.dedup_by(|right, left| {
            right.key == left.key && right.coordinate.same_field(&left.coordinate)
        });
        let (_handler_memory, handlers) = self.handler_index(context, inputs)?;
        for fact in inputs.iter() {
            checkpoint(context, 1).map_err(MapKernelFailure::Stop)?;
            let Fact::SourceFieldRevision {
                entity_id,
                locator,
                native_revision: Some(revision),
            } = fact
            else {
                continue;
            };
            let Some(locus) = field_key(*entity_id, locator) else {
                continue;
            };
            let key = (locus, *revision);
            let start = observed.partition_point(|entry| entry.key < key);
            for field in observed[start..]
                .iter()
                .take_while(|entry| entry.key == key)
            {
                checkpoint(context, 1).map_err(MapKernelFailure::Stop)?;
                let coordinate = self
                    .layout
                    .resolve_field_coordinate(self.contracts, field.owner, locator, |work| {
                        checkpoint(context, work)
                    })
                    .map_err(MapKernelFailure::Stop)?;
                if !coordinate.is_some_and(|coordinate| coordinate.same_field(&field.coordinate)) {
                    continue;
                }
                let key = (locus, field.coordinate.entity_kind());
                let start = handlers.partition_point(|handler| handler.key < key);
                let Some(handler) = handlers[start..]
                    .iter()
                    .take_while(|handler| handler.key == key)
                    .min_by_key(|handler| handler.ordinal)
                else {
                    continue;
                };
                if handler.read.matches_revision(revision.presence())
                    && handler.read.matches_effect(
                        source
                            .field_effect(context, *entity_id, field.coordinate)
                            .map_err(MapKernelFailure::Stop)?,
                    )
                {
                    return Ok(());
                }
            }
        }
        Err(MapKernelFailure::Domain(
            Denial::SourceInputUnconnected.into(),
        ))
    }

    fn handler_index<'a>(
        &self,
        context: &mut MapKernelContext<'_, '_>,
        inputs: &'a FactPayload,
    ) -> Result<(Option<ExecutionMemoryReservation>, Vec<IndexedHandler<'a>>), Stop> {
        let (memory, mut handlers) = self.reserve_index(context, inputs.len())?;
        for (ordinal, fact) in inputs.iter().enumerate() {
            checkpoint(context, 1).map_err(MapKernelFailure::Stop)?;
            let Some(read) = PerformedInput::from_fact(fact) else {
                continue;
            };
            let Some(key) = field_key(read.entity, read.locator) else {
                continue;
            };
            let Some(owner) = self.layout.entity_name(read.kind) else {
                continue;
            };
            let coordinate = self
                .layout
                .resolve_field_coordinate(self.contracts, owner, read.locator, |work| {
                    checkpoint(context, work)
                })
                .map_err(MapKernelFailure::Stop)?;
            if coordinate.is_some_and(|coordinate| coordinate.entity_kind() == read.kind) {
                handlers.push(IndexedHandler {
                    key: (key, read.kind),
                    ordinal,
                    read,
                });
            }
        }
        admit_sort(context, handlers.len())?;
        // Preserve the earliest read for each physical presence. Paired
        // inspection uses the earliest overall; independent inspection can
        // accept any completed read with the exact canonical effect.
        handlers.sort_unstable_by_key(|entry| (entry.key, entry.read.presence, entry.ordinal));
        handlers.dedup_by_key(|entry| (entry.key, entry.read.presence));
        Ok((memory, handlers))
    }

    fn reserve_index<T>(
        &self,
        context: &MapKernelContext<'_, '_>,
        capacity: usize,
    ) -> Result<(Option<ExecutionMemoryReservation>, Vec<T>), Stop> {
        let bytes = capacity
            .checked_mul(std::mem::size_of::<T>())
            .and_then(|value| u64::try_from(value).ok())
            .ok_or(MapKernelFailure::Stop(overflow()))?;
        let funding = self
            .execution
            .reserve_retained_memory_in_stage(context, bytes)
            .map_err(|cause| MapKernelFailure::Domain(ConnectionRefusal::StorageReservation(cause)))?;
        let mut index = Vec::new();
        index.try_reserve_exact(capacity).map_err(|cause| {
            MapKernelFailure::Domain(ConnectionRefusal::StorageAllocation(cause))
        })?;
        Ok((funding, index))
    }

    pub(super) fn projected(&self, entity: &str, aspect: &str, field: &str) -> bool {
        self.diagnostic
            .graph()
            .projections()
            .iter()
            .any(|projection| {
                projection.entity() == entity
                    && projection.aspect() == aspect
                    && projection.field() == field
            })
    }
}

struct IndexedHandler<'a> {
    key: (FieldKey<'a>, KindId),
    ordinal: usize,
    read: PerformedInput<'a>,
}

fn field_key(entity: EntityId, locator: &AspectFieldLocator) -> Option<FieldKey<'_>> {
    let [field] = locator.field_path().fields() else {
        return None;
    };
    Some((
        entity,
        locator.aspect().aspect_key().as_str(),
        field.as_str(),
    ))
}

fn overflow() -> worth_execution::MapKernelStop {
    worth_execution::MapKernelStop::WorkCounterOverflow
}

fn admit_sort(context: &mut MapKernelContext<'_, '_>, len: usize) -> Result<(), Stop> {
    let height = u64::from(usize::BITS - len.leading_zeros());
    let work = u64::try_from(len)
        .ok()
        .and_then(|len| len.checked_mul(height))
        .ok_or(MapKernelFailure::Stop(overflow()))?;
    checkpoint(context, work).map_err(MapKernelFailure::Stop)
}
