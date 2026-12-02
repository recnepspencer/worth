//! Descriptive prepared records stay under the actual candidate's live custody.
use super::PreparedRelationalCommitCandidate;

impl PreparedRelationalCommitCandidate {
    /// The canonical commit selected by this exact prepared candidate.
    pub fn prepared_commit_id(
        &self,
    ) -> Option<worth_relational_contracts::internal_port::history::data::coordinates::CommitId>
    {
        let payload = self
            ._payload
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Some(
            payload
                .as_ref()?
                .execution
                .canonical_envelope()
                .commit
                .commit_id,
        )
    }

    /// The shared storage-owned canonical change for this exact live candidate.
    /// Cost: one candidate lock and an Arc retain; no change re-projection.
    pub fn commit_change(
        &self,
    ) -> Option<
        std::sync::Arc<worth_relational_branch::internal_port::branch::maintenance::CommitChange>,
    > {
        let payload = self
            ._payload
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        payload
            .as_ref()?
            .execution
            .prepared_root()
            .commit_change()
            .cloned()
    }

    /// Actual native index-maintenance receipt for this live candidate.
    /// A verified no-index preparation returns an empty receipt; unavailable
    /// or consumed candidate custody returns None. No preparation is repeated.
    pub fn prepared_index_maintenance_work(
        &self,
    ) -> Option<worth_relational_contracts::internal_port::indexes::data::maintenance::DerivedIndexMaintenanceWork>{
        self._payload
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .map(|payload| payload.execution.prepared_index_maintenance_work())
    }

    /// Borrows the exact, already-prepared touch graph without copying it.
    /// The callback must not reenter this candidate. Consumed or revoked
    /// candidates return `None`, distinct from an available exact-empty graph.
    /// The graph describes this candidate; it grants no source currentness.
    pub fn with_prepared_descriptive_touches<T>(
        &self,
        visit: impl FnOnce(&worth_relational_branch::internal_port::history::data::canonical_commit_envelope::descriptive_touches::RelationalDescriptiveTouchGraph) -> T,
    ) -> Option<T> {
        let payload = self
            ._payload
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        payload
            .as_ref()
            .map(|payload| visit(payload.execution.descriptive_touches()))
    }

    /// Borrows the exact records already prepared for publication. The callback
    /// must not reenter this candidate. Consumed or revoked candidates have no
    /// prepared records; the callback is not invoked in that state.
    pub fn with_prepared_changed_records<T>(
        &self,
        visit: impl FnOnce(&[worth_relational_contracts::internal_port::transactions::data::primitives::RecordRef]) -> T,
    ) -> Option<T> {
        let payload = self
            ._payload
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        payload
            .as_ref()
            .map(|payload| visit(payload.execution.changed_records()))
    }

    /// Exact record count already finalized by this prepared publication.
    /// A consumed or revoked candidate has no prepared payload to inspect.
    pub fn prepared_changed_record_count(&self) -> Option<usize> {
        self._payload
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .map(|payload| payload.execution.changed_record_count())
    }
}
