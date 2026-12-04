//! Live original physical-read custody, issued only after native completion.
use super::super::retained_decision_facts::StorageControl;
use super::super::snapshot_lease::WorthQueryApplicationSnapshotLease;
use super::CompletedFactProjection;
use crate::domain_computation::primary_graph::application_attempt::fact::payload::FactPayload;
use std::sync::Arc;
use worth_query_execution_contracts::facade::StoreDenial;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::snapshots::SnapshotHandle;

pub struct CompletedOriginalRead {
    body: FactPayload,
    projection: Arc<CompletedFactProjection>,
    lease: WorthQueryApplicationSnapshotLease,
    _memory: Option<worth_execution::ExecutionMemoryReservation>,
    admission: crate::domain_computation::authorization::WorthQueryOperationAdmissionIdentity,
    graph_work: crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity,
}
impl CompletedOriginalRead {
    pub(super) fn from_native_completion(
        body: FactPayload,
        projection: Arc<CompletedFactProjection>,
        lease: WorthQueryApplicationSnapshotLease,
        admission: &crate::domain_computation::authorization::WorthQueryAdmittedOperation,
        control: StorageControl<'_, '_>,
    ) -> Result<(WorthQueryApplicationSnapshotLease, Option<Arc<Self>>), StoreDenial> {
        if !projection.physical() {
            return Ok((lease, None));
        }
        let memory = control.policy().reserve_memory(
            (worth_foundational::allocation_layout::arc_bytes::<Self>().expect("sized Arc layout"))
                as u64,
        );
        control.check_live()?;
        let memory = memory?;
        let (lease, retained) = lease.share_original(control)?;
        Ok((
            lease,
            Some(Arc::new(Self {
                body,
                projection,
                lease: retained,
                _memory: memory,
                admission: admission.admission_identity(),
                graph_work: admission.graph_work_session_identity(),
            })),
        ))
    }

    pub fn matches_body(
        &self,
        body: &FactPayload,
        projection: &Arc<CompletedFactProjection>,
    ) -> bool {
        self.body.same_backing(body) && Arc::ptr_eq(&self.projection, projection)
    }
    pub fn belongs_to_admission(
        &self,
        admission: crate::domain_computation::authorization::WorthQueryOperationAdmissionIdentity,
    ) -> bool {
        self.admission == admission
    }
    pub fn belongs_to_graph_work(
        &self,
        graph_work: crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity,
    ) -> bool {
        self.graph_work == graph_work
    }

    pub fn matches_applied_source(
        &self,
        candidate: &worth_relational::facade::runtime::RelationalPinnedRead<
            worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
        >,
        control: StorageControl<'_, '_>,
    ) -> Result<bool, StoreDenial> {
        control.check_live()?;
        Ok(self
            .lease
            .applied_projection()
            .is_some_and(|original| original.same_applied_read(candidate)))
    }

    pub fn matches_source(
        &self,
        runtime: &RelationalRuntime,
        snapshot: &SnapshotHandle,
        control: StorageControl<'_, '_>,
    ) -> Result<bool, StoreDenial> {
        // Both are actual live native observations. No digest or snapshot ID
        // substitutes for native source-position correspondence.

        if self.lease.applied_projection().is_some() {
            return Ok(false);
        }
        let truth = runtime.read_truth();
        let original = truth.positioned_snapshot(self.lease.snapshot());
        let current = truth.positioned_snapshot(snapshot);
        control.check_live()?;
        match (original, current) {
            (Ok(original), Ok(current)) => Ok(original == current),
            _ => Ok(false),
        }
    }
}
