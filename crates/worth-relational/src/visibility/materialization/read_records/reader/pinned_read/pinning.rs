use worth_relational_publication::internal_port::visibility::materialization::read_records::reader::pinned_read::RelationalPinnedReadOwnerPort as _;
use super::*;
use crate::visibility::materialization::read_records::reader::context::VisibilityReadContext;
use crate::visibility::snapshot_states::resolution::resolve_snapshot_binding;

impl VisibilityReadContext<'_> {
    /// Capture native immutable custody while the installed owner is borrowed.
    /// Only selected index handles are retained. Genuine index absence remains absent;
    /// no later read is permitted to consult a current generation registry.
    pub fn pin_read_capability(
        &self,
        handle: &SnapshotHandle,
        selected_indexes: &[DerivedIndexId],
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<RelationalPinnedRead, RelationalPinnedReadAdmissionDenial> {
        self.pin_read_capability_checked(
            handle,
            selected_indexes,
            request,
            |_| Ok(()),
            std::convert::identity,
        )
    }

    /// Validate each semantic definition before touching its generation payload.
    pub(crate) fn pin_read_capability_checked<E>(
        &self,
        handle: &SnapshotHandle,
        selected_indexes: &[DerivedIndexId],
        request: &worth_execution::ExecutionRequest<'_, '_>,
        validate: impl Fn(&crate::indexes::data::DerivedIndexDefinition) -> Result<(), E>,
        denied: impl Fn(RelationalPinnedReadAdmissionDenial) -> E,
    ) -> Result<RelationalPinnedRead, E> {
        use RelationalPinnedReadAdmissionDenial as Denial;
        request
            .check_live()
            .map_err(|stop| denied(Denial::Request(stop.into())))?;
        let (snapshot, basis) = resolve_snapshot_binding(self.runtime, handle)
            .ok_or_else(|| denied(Denial::SnapshotUnavailable))?;
        self.pin_snapshot(
            snapshot,
            SnapshotReadBasis::New(basis),
            selected_indexes,
            request,
            validate,
            denied,
        )
    }

    /// Continue one read with the Native residency and isolated dictionary
    /// already admitted for its handle. The installed indexes, naming posture
    /// and request liveness are observed again for this stage.
    pub fn continue_snapshot_read(
        &self,
        earlier: &RelationalPinnedRead,
        selected_indexes: &[DerivedIndexId],
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<RelationalPinnedRead, RelationalPinnedReadAdmissionDenial> {
        use RelationalPinnedReadAdmissionDenial as Denial;
        request
            .check_live()
            .map_err(|stop| Denial::Request(stop.into()))?;
        let snapshot = earlier.snapshot();
        if !self.snapshot_is_readable(snapshot) {
            return Err(Denial::SnapshotUnavailable);
        }
        self.pin_snapshot(
            snapshot.clone(),
            SnapshotReadBasis::Admitted(earlier.resident_basis()),
            selected_indexes,
            request,
            |_| Ok(()),
            std::convert::identity,
        )
    }

    fn pin_snapshot<E>(
        &self,
        snapshot: SnapshotHandle,
        basis: SnapshotReadBasis<'_>,
        selected_indexes: &[DerivedIndexId],
        request: &worth_execution::ExecutionRequest<'_, '_>,
        validate: impl Fn(&crate::indexes::data::DerivedIndexDefinition) -> Result<(), E>,
        denied: impl Fn(RelationalPinnedReadAdmissionDenial) -> E,
    ) -> Result<RelationalPinnedRead, E> {
        use RelationalPinnedReadAdmissionDenial as Denial;
        let schema_version = basis
            .selected()
            .projection_root()
            .schema_authority()
            .schema_version();
        let (basis, indexes) = self.pin_indexes(
            basis,
            schema_version,
            selected_indexes,
            request,
            validate,
            &denied,
        )?;
        let context = self
            .query_plan_context_at_basis(&snapshot, basis.basis())
            .ok_or_else(|| denied(Denial::SnapshotUnavailable))?;
        let naming = self.settled_aggregate_naming(&basis);
        Ok(RelationalPinnedRead::capture_exact_pin(
            self.runtime.current_version_id(),
            self.runtime.services.instrumentation.clone(),
            snapshot,
            basis,
            context,
            indexes,
            naming,
        ))
    }
}

impl VisibilityReadContext<'_> {
    /// Pin an owner-issued exact projection without opening a tracked snapshot.
    ///
    /// The view must belong to this runtime and retain an exact native basis.
    /// Its immutable root, symbol dictionary and selected index handles stay
    /// shared with their original storage owners through the last pin clone.
    /// This capability has no operational snapshot identity and cannot open a
    /// snapshot query-plan door. The caller's request still checks liveness.
    pub fn pin_view_read_capability(
        &self,
        view: &crate::visibility::materialization::read_records::projection::view::VisibilityProjectionView,
        selected_indexes: &[DerivedIndexId],
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<RelationalPinnedRead<()>, RelationalPinnedReadAdmissionDenial> {
        self.pin_view_read_capability_checked(
            view,
            selected_indexes,
            request,
            |_| Ok(()),
            std::convert::identity,
        )
    }

    pub(crate) fn pin_view_read_capability_checked<E>(
        &self,
        view: &crate::visibility::materialization::read_records::projection::view::VisibilityProjectionView,
        selected_indexes: &[DerivedIndexId],
        request: &worth_execution::ExecutionRequest<'_, '_>,
        validate: impl Fn(&crate::indexes::data::DerivedIndexDefinition) -> Result<(), E>,
        denied: impl Fn(RelationalPinnedReadAdmissionDenial) -> E,
    ) -> Result<RelationalPinnedRead<()>, E> {
        use RelationalPinnedReadAdmissionDenial as Denial;
        request
            .check_live()
            .map_err(|stop| denied(Denial::Request(stop.into())))?;
        if !view.is_from_runtime(self.runtime.runtime_instance_id()) {
            return Err(denied(Denial::SnapshotUnavailable));
        }
        let basis = view
            .retain_exact_basis()
            .ok_or_else(|| denied(Denial::SnapshotUnavailable))?;
        let (schema_version, descriptor_semantics_version, evidence_basis) =
            basis.projection_root().query_schema_context();
        let context = QueryPlanContextId {
            runtime_instance_id: self.runtime.runtime_instance_id(),
            // Observations carry an exact root, but no operational snapshot identity.
            // This metadata cannot open a snapshot/plan door on a `()` pin.
            snapshot_id: crate::snapshots::data::SnapshotId(0),
            version_id: basis.version_id(),
            schema_version,
            descriptor_semantics_version,
            evidence_basis,
        };
        let (basis, indexes) = self.pin_indexes(
            SnapshotReadBasis::New(basis),
            schema_version,
            selected_indexes,
            request,
            validate,
            denied,
        )?;
        let (current_version, instrumentation, _) = view.retain_pinning_metadata();
        let naming = self.settled_aggregate_naming(&basis);
        Ok(RelationalPinnedRead::capture_exact_pin(
            current_version,
            instrumentation,
            (),
            basis,
            context,
            indexes,
            naming,
        ))
    }

    fn settled_aggregate_naming(
        &self,
        basis: &ResidentVisibilitySnapshotBasis,
    ) -> Option<std::sync::Arc<worth_relational_lineage::internal_port::runtime::state::subsystems::lineage::pinned_naming_basis::PinnedBranchNamingBasis>>{
        let selected = basis.basis();
        if !selected
            .projection_root()
            .schema_authority()
            .registry()
            .has_kind_name_schemes()
        {
            return None;
        }
        let commit = selected.commit_id()?;
        if self
            .runtime
            .publication_binding()
            .has_unsettled_publication_through(commit)
        {
            return None;
        }
        Some(std::sync::Arc::new(
            self.runtime
                .lineage
                .pin_branch_naming(selected.branch_id(), commit),
        ))
    }

    fn pin_indexes<E>(
        &self,
        basis: SnapshotReadBasis<'_>,
        schema: crate::schema::data::SchemaVersionId,
        selected_indexes: &[DerivedIndexId],
        request: &worth_execution::ExecutionRequest<'_, '_>,
        validate: impl Fn(&crate::indexes::data::DerivedIndexDefinition) -> Result<(), E>,
        denied: impl Fn(RelationalPinnedReadAdmissionDenial) -> E,
    ) -> Result<(ResidentVisibilitySnapshotBasis, PinnedIndexes), E> {
        use RelationalPinnedReadAdmissionDenial as Denial;
        let mut definitions = smallvec::SmallVec::<[_; 1]>::new();
        for &index in selected_indexes {
            let definition = self
                .runtime
                .indexes
                .definition(index)
                .ok_or_else(|| denied(Denial::IndexNotInstalled(index)))?;
            validate(&definition)?;
            definitions.push((index, definition));
        }
        let basis = match basis {
            SnapshotReadBasis::New(basis) => ResidentVisibilitySnapshotBasis::admit(
                basis,
                request,
                &self.runtime.services.symbols,
            )
            .map_err(|cause| denied(Denial::Request(cause)))?,
            SnapshotReadBasis::Admitted(basis) => {
                crate::execution::check_request(request)
                    .map_err(|cause| denied(Denial::Request(cause)))?;
                basis.clone()
            }
        };
        if !definitions.is_empty() {
            self.runtime
                .indexes
                .definition_read_binding()
                .demand_checkpoint_image(request)
                .map_err(|failure| denied(Denial::Request(failure.into())))?;
        }
        let indexes = PinnedIndexes::pin(definitions, |index, definition| {
            self.runtime
                .indexes
                .exact_generation(
                    index,
                    definition.branch_scoped.then_some(basis.branch_id()),
                    basis.version_id(),
                    schema,
                )
                .map(Into::into)
        });
        Ok((basis, indexes))
    }
}

enum SnapshotReadBasis<'a> {
    New(VisibilitySnapshotBasis),
    Admitted(&'a ResidentVisibilitySnapshotBasis),
}

impl SnapshotReadBasis<'_> {
    fn selected(&self) -> &VisibilitySnapshotBasis {
        match self {
            Self::New(basis) => basis,
            Self::Admitted(resident) => resident.basis(),
        }
    }
}

#[cfg(test)]
#[path = "pinning_tests.rs"]
mod tests;
