//! Physical point reads and the protected ordered-window route.
use crate::physical_runtime::cache::staging::OperationAllocationGrant;
use worth_store_physical_format::{PersistedRecordIdentity, RootRoutingCoordinateKey};

use super::super::manifest_routing::{
    ManifestDiscoveryCounterSnapshot, ManifestLookupFailure, ManifestReader,
};
use super::{
    manifest_failure, CurrentPhysicalRecordPlacement, PhysicalRecordId, PhysicalRecordReader,
    RecordReadDenial, RecordReadError, RecordReadLimits, RecordReadObservation, RecordReadSession,
};
use crate::physical_runtime::record_serving::RecordReadWorkDenial;

impl PhysicalRecordReader {
    /// Locates a record and opens a bounded read session.
    ///
    /// The caller-supplied limits are checked before payload streaming. A
    /// pressure denial is available through `RecordReadError::pressure`.
    pub fn open(
        &self,
        record: PhysicalRecordId,
        limits: RecordReadLimits,
    ) -> Result<RecordReadSession, RecordReadError> {
        self.open_with_manifest_lookup(record, limits, |reader, allocation, record, counters| {
            reader.locate(allocation, record, counters)
        })
    }

    /// A consecutive, protected journal read reuses coordinate scratch.
    pub(in crate::physical_runtime) fn open_journal_window_record(
        &self,
        record: PhysicalRecordId,
        limits: RecordReadLimits,
        scratch: &mut Vec<RootRoutingCoordinateKey>,
    ) -> Result<RecordReadSession, RecordReadError> {
        self.open_with_manifest_lookup(record, limits, |reader, allocation, record, counters| {
            reader.locate_borrowed(allocation, record, counters, scratch)
        })
    }

    fn open_with_manifest_lookup(
        &self,
        record: PhysicalRecordId,
        limits: RecordReadLimits,
        locate: impl FnOnce(
            &ManifestReader<'static>,
            &OperationAllocationGrant,
            PersistedRecordIdentity,
            &mut ManifestDiscoveryCounterSnapshot,
        )
            -> Result<Option<CurrentPhysicalRecordPlacement>, ManifestLookupFailure>,
    ) -> Result<RecordReadSession, RecordReadError> {
        let _call = self.admit_read_call()?;
        let mut observation = RecordReadObservation::default();
        self.protection.require_live().map_err(|_| {
            RecordReadError::new(
                RecordReadDenial::PhysicalWork(RecordReadWorkDenial::RuntimeReleased),
                observation,
            )
        })?;
        let runtime = self.runtime.upgrade().ok_or_else(|| {
            RecordReadError::new(RecordReadDenial::ServingRequiresInspection, observation)
        })?;
        runtime.health.permit().map_err(|_| {
            RecordReadError::new(RecordReadDenial::ServingRequiresInspection, observation)
        })?;
        let allocation = self.begin_record_read_allocation(record, observation)?;
        let mut discovery = ManifestDiscoveryCounterSnapshot::default();
        let manifest = ManifestReader::serving(
            self.residency.clone(),
            self.format,
            self.access,
            self.current_root.manifest().clone(),
        );
        let placement = locate(&manifest, &allocation, record.persisted(), &mut discovery);
        observation.observe_manifest(discovery);
        let placement = placement.map_err(|failure| {
            self.read_error_for_record(record, manifest_failure(failure), observation)
        })?;
        let placement = placement
            .ok_or_else(|| RecordReadError::new(RecordReadDenial::RecordNotFound, observation))?;
        self.require_caller_limit(placement.payload_bytes(), limits, &mut observation)?;
        self.open_known_placement_with_allocation(record, placement, observation, allocation)
    }
}
