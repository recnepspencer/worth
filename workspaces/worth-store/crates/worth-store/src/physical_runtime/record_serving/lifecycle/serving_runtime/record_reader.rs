use crate::physical_runtime::durability::CommittedRoot;
use std::sync::Arc;

use super::ServingPhysicalRuntime;
use crate::physical_runtime::{
    stability::PhysicalRootReadLease, PhysicalReadProtectionDenial, PhysicalRecordReader,
};

impl ServingPhysicalRuntime {
    pub(in crate::physical_runtime) fn owns_reader(&self, reader: &PhysicalRecordReader) -> bool {
        reader.store == self.store_identity()
            && reader.generation == self.observations.generation
            && self.observations.execution.owns_runtime(&reader.runtime)
    }

    /// Retain the exact same protected root for an owned stream that resolves
    /// successive records without acquiring a reader of a newer root.
    pub(in crate::physical_runtime) fn retain_record_reader(
        &self,
        reader: &PhysicalRecordReader,
    ) -> Result<PhysicalRecordReader, PhysicalReadProtectionDenial> {
        assert!(self.owns_reader(reader));
        let parts = self.read_parts()?;
        Ok(self.reader_from_captured_root(
            &parts,
            reader.current_root.clone(),
            reader.protection.clone(),
        ))
    }

    pub(in crate::physical_runtime) fn recovery_retained_record_reader(
        &self,
    ) -> Result<Option<PhysicalRecordReader>, PhysicalReadProtectionDenial> {
        let parts = self.read_parts()?;
        Ok(parts
            .publication
            .capture_recovery_retained_root()?
            .map(|(root, lease)| {
                self.reader_from_captured_root(
                    &parts,
                    Arc::new(CommittedRoot::on_media(root)),
                    lease,
                )
            }))
    }

    /// Captures every C.10 retained root with a shared live registration.
    /// The registry extends each lease atomically with its manifest snapshot.
    pub(in crate::physical_runtime) fn retained_record_readers(
        &self,
        maximum_roots: usize,
    ) -> Result<Vec<PhysicalRecordReader>, PhysicalReadProtectionDenial> {
        let parts = self.read_parts()?;
        let retained = parts
            .read_protection
            .registry()
            .snapshot_retained_roots(maximum_roots)?
            .into_iter()
            .map(|(root, lease)| {
                self.reader_from_captured_root(
                    &parts,
                    Arc::new(CommittedRoot::on_media(root)),
                    lease,
                )
            })
            .collect();
        Ok(retained)
    }

    /// Atomically captures and protects the current root for this acquisition.
    pub fn records(&self) -> Result<PhysicalRecordReader, PhysicalReadProtectionDenial> {
        let parts = self.read_parts()?;
        let (current_root, protection) = parts.publication.capture_read_root()?;
        Ok(self.reader_from_captured_root(&parts, current_root, protection))
    }

    /// Admit one actual protected reader without waiting for any capture lock.
    /// A refusal installs nothing. Liveness is checked before installation;
    /// accepted custody is returned even if the request stops immediately after.
    /// The caller must retain that reader before its next fallible consultation.
    pub fn try_records_for_checkpoint(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<PhysicalRecordReader, crate::physical_runtime::PhysicalCheckpointReadProtectionDenial>
    {
        let parts = self
            .read_parts()
            .map_err(crate::physical_runtime::PhysicalCheckpointReadProtectionDenial::Protection)?;
        let (root, protection) = parts.publication.try_capture_read_root(request)?;
        Ok(self.reader_from_captured_root(&parts, root, protection))
    }

    pub(super) fn read_parts(
        &self,
    ) -> Result<super::ServingParts<'_>, PhysicalReadProtectionDenial> {
        self.admit_parts()
            .map_err(PhysicalReadProtectionDenial::Shutdown)
    }

    /// Consumes an already captured root without selecting a newer root.
    pub(super) fn reader_from_captured_root(
        &self,
        parts: &super::PhysicalStoreInstanceParts,
        current_root: Arc<CommittedRoot>,
        protection: PhysicalRootReadLease,
    ) -> PhysicalRecordReader {
        let read = super::super::super::CanonicalRecordReadPort::new(
            &parts.work_runtime,
            parts.core.lifecycle_generation(),
            parts.work_admission,
            parts.dispatch_admission.clone(),
            parts.record_work.clone(),
        );
        let mutation = super::super::super::CanonicalRecordMutationPort::new(
            &parts.work_runtime,
            parts.core.lifecycle_generation(),
            parts.work_admission,
            parts.dispatch_admission.clone(),
            parts.record_work.clone(),
        );
        let frame_ports = parts.residency.ports().clone();
        let source =
            super::super::super::residency::frame_loading::CanonicalFrameReadSource::new(read);
        // A committed WAL-first root can still name resident dirty candidates.
        let source = if current_root.pending_deltas() == 0 {
            source.with_serving_cache(frame_ports.frame_cache().clone())
        } else {
            source
        };
        let writeback = mutation.frame_writeback_port(frame_ports.clone());
        PhysicalRecordReader {
            execution: self.physical_work_execution(),
            store: self.store_identity(),
            format: parts.format,
            access: parts.access,
            current_root,
            protection,
            generation: parts.core.lifecycle_generation(),
            runtime: std::sync::Arc::downgrade(&parts.work_runtime),
            lifecycle: parts.record_owner.reader(),
            residency: super::super::super::residency::PhysicalResidencyWorkPort::new(
                frame_ports,
                source,
                writeback,
                parts.core.lifecycle_state(),
            ),
        }
    }
}
