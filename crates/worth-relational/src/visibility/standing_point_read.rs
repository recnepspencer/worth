//! Borrowed single-entity equality point read directly over an admitted
//! immutable branch observation without opening an active `SnapshotHandle` or
//! cloning symbol tables, `OperationResidency`, or `ProjectionAspectScope`.
//!
//! If the target partition is not resident with admitted symbols, the index
//! generation is missing or non-unique, the snapshot ceiling is reached, or
//! any validation fails, returns `Ok(None)` so the caller falls back
//! fail-closed to the ordinary snapshot-pinned path.
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{
    AspectFieldLocator, AspectKey, AspectValue, AuthoritativeRecordAspectState,
    ContractValidatedAspectValueView, FieldKey,
};
use worth_relational_branch::internal_port::mvcc::observation::RelationalBranchObservationOwnerPort as _;

use crate::branch::basis::AdmittedRelationalBranchBasis;
use crate::identity::data::{EntityId, KindId, VersionId};
use crate::indexes::data::{
    DerivedIndexEntries, DerivedIndexGenerationId, DerivedIndexId, DerivedIndexKind,
};
use crate::runtime::state::subsystems::services::symbol_table::RuntimeSymbolTable;
use crate::schema::data::LoweredAspectContractPlan;
use crate::snapshots::data::SnapshotId;
use crate::storage::data::{
    AuthoritativeFieldComparisonKey, RelationalFieldPresence, RelationalFieldRevision,
};
use crate::storage::residency::PartitionHeadProbe;
use crate::storage::substrate::FieldRevisions;
use crate::visibility::materialization::read_records::projection::RelationalProjectedFieldObservation;
use crate::visibility::materialization::read_records::reader::context::VisibilityReadContext;

/// Borrowed single-entity projection view for a resident standing point read.
pub struct StandingPointReadRecord<'a> {
    entity_id: EntityId,
    aspect_state: Option<&'a AuthoritativeRecordAspectState>,
    aspect_plan: Option<&'a LoweredAspectContractPlan>,
    symbols: &'a RuntimeSymbolTable,
    revisions: Option<&'a FieldRevisions>,
    created: VersionId,
}

impl<'a> StandingPointReadRecord<'a> {
    pub const fn entity_id(&self) -> EntityId {
        self.entity_id
    }

    pub fn observe_aspect_field(
        &self,
        aspect: &AspectKey,
        field: &FieldKey,
    ) -> RelationalProjectedFieldObservation<'a> {
        use RelationalProjectedFieldObservation as Observation;
        let Some(value) = self.aspect_state.and_then(|state| state.get(aspect)) else {
            return Observation::AspectAbsent;
        };
        match value.view() {
            ContractValidatedAspectValueView::Scalar(scalar) => {
                let installed = self.aspect_plan.is_some_and(|plan| {
                    plan.executable_bindings.iter().any(|binding| {
                        binding.aspect_key() == aspect
                            && binding.targets_entity_scalar_field(field)
                            && &binding.contract == value.contract()
                    })
                });
                if installed {
                    Observation::Present(scalar)
                } else {
                    Observation::UnsupportedAspectShape
                }
            }
            ContractValidatedAspectValueView::Struct(value) => value
                .get(field)
                .map_or(Observation::FieldAbsent, Observation::Present),
        }
    }

    pub fn observed_field_revision(
        &self,
        aspect: &AspectKey,
        field: &FieldKey,
    ) -> Option<RelationalFieldRevision> {
        let revisions = self.revisions?;
        let (aspect_sym, field_sym) = self.symbols.with_read(|symbols| {
            (
                symbols.symbol(aspect.as_str()),
                symbols.symbol(field.as_str()),
            )
        });
        let revision = aspect_sym
            .zip(field_sym)
            .and_then(|key| revisions.get(&key))
            .copied();
        Some(revision.unwrap_or(RelationalFieldRevision::new(
            self.created,
            RelationalFieldPresence::Absent,
        )))
    }
}

/// Summary metadata returned alongside a successful standing point read.
pub struct StandingPointReadOutcome<T> {
    pub entity_id: EntityId,
    pub snapshot_id: SnapshotId,
    pub version_id: VersionId,
    pub generation_id: DerivedIndexGenerationId,
    pub value: T,
}

impl VisibilityReadContext<'_> {
    /// Executes a single-entity equality lookup and projection directly against
    /// an admitted branch basis's resident head partition without registering
    /// an active `SnapshotHandle` or cloning symbol tables.
    ///
    /// Returns `None` on any cold partition, missing index generation,
    /// non-unique match, snapshot ceiling pressure, or request stop so the
    /// caller falls back fail-closed to the ordinary path.
    #[allow(clippy::too_many_arguments)]
    pub fn execute_standing_point_read<T>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        basis: &AdmittedRelationalBranchBasis,
        index: DerivedIndexId,
        expected_kind: KindId,
        locator: &AspectFieldLocator,
        expected_value: &AspectValue,
        project: impl FnOnce(&StandingPointReadRecord<'_>) -> Option<T>,
    ) -> Option<StandingPointReadOutcome<T>> {
        if execution.check_live().is_err() {
            return None;
        }
        let runtime = self.runtime();
        if basis.identity().runtime_instance_id() != runtime.runtime_instance_id() {
            return None;
        }
        if let Some(maximum) = runtime.config.publication.policy.max_active_snapshot_handles {
            if runtime.visibility.active_snapshot_count() >= maximum {
                return None;
            }
        }
        let observation = basis.observation();
        let version_id = observation.version_id();
        let selected_root = observation.selected_root();
        let schema_version = selected_root.schema_authority().schema_version();
        let definition = runtime.indexes.definition(index)?;
        let DerivedIndexKind::EntityField { field_locator } = &definition.kind else {
            return None;
        };
        if field_locator != locator {
            return None;
        }
        let generation = runtime.indexes.exact_generation(
            index,
            definition
                .branch_scoped
                .then_some(basis.identity().branch_id()),
            version_id,
            schema_version,
        )?;
        let DerivedIndexEntries::EntityField(entries) = &generation.entries else {
            return None;
        };
        let key = AuthoritativeFieldComparisonKey::from_aspect_value(expected_value);
        let rows = entries.get(&key)?;
        if rows.len() != 1 {
            return None;
        }
        let candidate = *rows.iter().next()?;
        let root_read = selected_root.read();
        let PartitionHeadProbe::Resident(partition) =
            root_read.peek_head_region_with_symbols(candidate.partition_id, &runtime.services.symbols)
        else {
            return None;
        };
        let slot = partition.entity_arena().get_slot(candidate.slot_index())?;
        if !slot.is_live()
            || (!candidate.generation.is_zero()
                && slot.generation() != candidate.generation_value())
            || slot.kind_id() != Some(expected_kind)
        {
            return None;
        }
        let aspect_state = slot.extra().authoritative_aspect_state();
        let aspect_plan = selected_root
            .schema_authority()
            .entity_aspect_plan(expected_kind);
        let actual_entity_id = EntityId::new(
            candidate.partition_id,
            candidate.local_slot_value(),
            slot.generation(),
        );
        let created = partition
            .entity_arena()
            .created_at_for_slot(candidate.slot_index())?;
        let record = StandingPointReadRecord {
            entity_id: actual_entity_id,
            aspect_state,
            aspect_plan,
            symbols: &runtime.services.symbols,
            revisions: partition
                .entity_arena()
                .field_revisions_at(candidate.slot_index()),
            created,
        };
        if !matches_locator(&record, locator, expected_value) {
            return None;
        }
        let value = project(&record)?;
        let snapshot_id = runtime.visibility.allocate_snapshot_id()?;
        Some(StandingPointReadOutcome {
            entity_id: actual_entity_id,
            snapshot_id,
            version_id,
            generation_id: generation.generation_id,
            value,
        })
    }
}

fn matches_locator(
    record: &StandingPointReadRecord<'_>,
    locator: &AspectFieldLocator,
    expected_value: &AspectValue,
) -> bool {
    let [field] = locator.field_path().fields() else {
        return false;
    };
    matches!(
        record.observe_aspect_field(locator.aspect().aspect_key(), field),
        RelationalProjectedFieldObservation::Present(actual) if actual == expected_value
    )
}
