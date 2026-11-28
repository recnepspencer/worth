mod clock;
use std::sync::Arc;

use crate::branch::owner_services::basis_port::denial_mapping::map_observation_admission_denial;
use crate::branch::owner_services::owner::basis::map_basis_registry_denial;
use crate::branch::owner_services::{SignalBranchCellIncarnation, SignalOwner};
use crate::branch::AdmittedSignalBranchBasis;
use crate::data::resource::{
    InFlightResourceRequest, RawCompletionEnvelope, ResourceCancellationReason,
    ResourceCancellationReport, ResourceCompletionAdmissionReport, ResourceNodeId,
    ResourceRequestAdmissionReport, ResourceRequestHandle, ResourceRetryAdmissionReport,
    ResourceRetryScheduleReport, ResourceRevalidationIntent, ResourceRevalidationReport,
    ResourceTimeoutReport,
};

use super::issuance::SignalConditionalServiceAuthority;
use super::{
    SignalConditionalExecutionPort, SignalConditionalServiceExecutionDenial,
    SignalInstalledDefinitionBinding,
};

mod completion_admission;
mod completion_commit;
mod initial_request;
mod managed_queue;
mod managed_replacement;
mod managed_request;
mod process_local_release;
mod process_local_retry;
mod stale_after;
pub use process_local_retry::SignalOwnedAsyncReleasedRetry;
mod retention_obligation;
mod retention_storage_for_test;
pub(crate) use retention_obligation::SignalOwnedAsyncRetentionObligation;
pub use retention_storage_for_test::SignalOwnedAsyncRetentionStorageForTest;
mod wake_observation_for_test;
pub use completion_admission::SignalOwnedAsyncCompletionAdmission;
pub use completion_commit::SignalOwnedAsyncCompletionCommit;
pub(crate) use completion_commit::SignalOwnedAsyncCompletionCommitState;
pub(crate) use initial_request::SignalOwnedAsyncManagedAdmissionState;
pub use managed_queue::{SignalOwnedAsyncManagedQueueBinding, SignalOwnedAsyncQueueDenial};
pub use managed_request::{
    SignalOwnedAsyncManagedAdmission, SignalOwnedAsyncManagedProgress,
    SignalOwnedAsyncManagedReport,
};
pub(crate) use managed_request::{
    SignalOwnedAsyncManagedHandoff, SignalOwnedAsyncManagedQueueHandoff,
    SignalOwnedAsyncManagedWakeCleanup,
};
pub use process_local_release::{
    SignalOwnedAsyncReleasedResource, SignalOwnedAsyncResourceReleaseRefusal,
};
pub(crate) use stale_after::SignalOwnedAsyncTerminalRelease;

/// Opaque proof that one presealed resource definition belongs to this exact
/// conditional service occurrence. Copying node text cannot manufacture it.
#[derive(Clone)]
pub struct SignalOwnedAsyncSourceBinding {
    target: SignalOwnedAsyncTarget,
    basis: AdmittedSignalBranchBasis,
    authority: Arc<SignalConditionalServiceAuthority>,
    definition: SignalInstalledDefinitionBinding,
    incarnation: SignalBranchCellIncarnation,
}

#[derive(Clone)]
enum SignalOwnedAsyncTarget {
    Resource(ResourceNodeId),
    Keyed(Arc<crate::data::async_node::AsyncKeyedNodeCapabilityBinding>),
}

/// Signal-owned request result retained by Bridge without graph access.
pub struct SignalOwnedAsyncRequestAdmission {
    report: ResourceRequestAdmissionReport,
    in_flight: InFlightResourceRequest,
}

pub struct SignalOwnedAsyncRevalidationAdmission {
    report: ResourceRevalidationReport,
    in_flight: Option<InFlightResourceRequest>,
}

pub struct SignalOwnedAsyncTimeoutAdmission {
    report: ResourceTimeoutReport,
}

pub struct SignalOwnedAsyncRetrySchedule {
    origin: SignalOwnedAsyncSourceBinding,
    report: ResourceRetryScheduleReport,
}

pub struct SignalOwnedAsyncRetryAdmission {
    report: ResourceRetryAdmissionReport,
    in_flight: Option<InFlightResourceRequest>,
}

impl SignalOwnedAsyncSourceBinding {
    fn node(&self) -> ResourceNodeId {
        match &self.target {
            SignalOwnedAsyncTarget::Resource(node) => *node,
            SignalOwnedAsyncTarget::Keyed(key) => ResourceNodeId::from_node(key.node()),
        }
    }

    pub fn keyed_capability(
        &self,
    ) -> Option<&crate::data::async_node::AsyncKeyedNodeCapabilityBinding> {
        match &self.target {
            SignalOwnedAsyncTarget::Resource(_) => None,
            SignalOwnedAsyncTarget::Keyed(key) => Some(key),
        }
    }
}

impl SignalOwnedAsyncRequestAdmission {
    pub(crate) fn new(
        report: ResourceRequestAdmissionReport,
        in_flight: InFlightResourceRequest,
    ) -> Self {
        Self { report, in_flight }
    }

    pub fn report(&self) -> &ResourceRequestAdmissionReport {
        &self.report
    }

    pub fn in_flight(&self) -> &InFlightResourceRequest {
        &self.in_flight
    }
}

impl SignalOwnedAsyncRevalidationAdmission {
    pub fn report(&self) -> &ResourceRevalidationReport {
        &self.report
    }

    pub fn in_flight(&self) -> Option<&InFlightResourceRequest> {
        self.in_flight.as_ref()
    }
}

impl SignalOwnedAsyncTimeoutAdmission {
    pub fn report(&self) -> &ResourceTimeoutReport {
        &self.report
    }
}

impl SignalOwnedAsyncRetrySchedule {
    fn new(origin: SignalOwnedAsyncSourceBinding, report: ResourceRetryScheduleReport) -> Self {
        Self { origin, report }
    }

    pub fn report(&self) -> &ResourceRetryScheduleReport {
        &self.report
    }
}

impl SignalOwnedAsyncRetryAdmission {
    pub fn report(&self) -> &ResourceRetryAdmissionReport {
        &self.report
    }

    pub fn in_flight(&self) -> Option<&InFlightResourceRequest> {
        self.in_flight.as_ref()
    }
}

impl<D, I, T> SignalConditionalExecutionPort<D, I, T>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord,
    T: Copy + Ord,
{
    /// Install a declared resource against this genuine recovered branch.
    /// This issues fresh derived state; it restores no request, queue or port.
    pub fn readmit_owned_async_source_definition(
        &self,
        basis: &AdmittedSignalBranchBasis,
        declaration: crate::data::resource::ResourceNodeDeclaration,
    ) -> Result<
        crate::data::resource::LoweredResourceDescriptor,
        SignalConditionalServiceExecutionDenial,
    > {
        self.readmit_owned_async_definition(basis, declaration, None)
    }

    pub fn readmit_keyed_owned_async_source_definition(
        &self,
        basis: &AdmittedSignalBranchBasis,
        declaration: crate::data::resource::ResourceNodeDeclaration,
        key: &crate::data::output::KeyedComputation,
    ) -> Result<
        crate::data::resource::LoweredResourceDescriptor,
        SignalConditionalServiceExecutionDenial,
    > {
        self.readmit_owned_async_definition(basis, declaration, Some(key))
    }

    fn readmit_owned_async_definition(
        &self,
        basis: &AdmittedSignalBranchBasis,
        declaration: crate::data::resource::ResourceNodeDeclaration,
        key: Option<&crate::data::output::KeyedComputation>,
    ) -> Result<
        crate::data::resource::LoweredResourceDescriptor,
        SignalConditionalServiceExecutionDenial,
    > {
        self.with_owned_async_cell(basis, |cell, admission| {
            cell.readmit_conditional_owned_async_definition(
                admission,
                basis,
                &self.definition,
                declaration,
                key,
            )
        })
    }

    pub fn bind_owned_async_source(
        &self,
        basis: &AdmittedSignalBranchBasis,
        node: ResourceNodeId,
    ) -> Result<SignalOwnedAsyncSourceBinding, SignalConditionalServiceExecutionDenial> {
        self.with_owned_async_cell(basis, |cell, admission| {
            cell.admit_conditional_owned_async_source(admission, basis, &self.definition, node)
        })?;
        Ok(SignalOwnedAsyncSourceBinding {
            target: SignalOwnedAsyncTarget::Resource(node),
            basis: basis.clone(),
            authority: Arc::clone(&self.authority),
            definition: self.definition.clone(),
            incarnation: self.incarnation,
        })
    }

    pub fn bind_keyed_owned_async_source(
        &self,
        basis: &AdmittedSignalBranchBasis,
        node: ResourceNodeId,
        key: &crate::data::output::KeyedComputation,
    ) -> Result<SignalOwnedAsyncSourceBinding, SignalConditionalServiceExecutionDenial> {
        let keyed = self.with_owned_async_cell(basis, |cell, admission| {
            cell.admit_conditional_keyed_owned_async_source(
                admission,
                basis,
                &self.definition,
                node,
                key,
            )
        })?;
        Ok(SignalOwnedAsyncSourceBinding {
            target: SignalOwnedAsyncTarget::Keyed(Arc::new(keyed)),
            basis: basis.clone(),
            authority: Arc::clone(&self.authority),
            definition: self.definition.clone(),
            incarnation: self.incarnation,
        })
    }

    pub fn admit_owned_async_completion(
        &self,
        binding: &SignalOwnedAsyncSourceBinding,
        raw: RawCompletionEnvelope,
    ) -> Result<SignalOwnedAsyncCompletionAdmission, SignalConditionalServiceExecutionDenial> {
        self.require_owned_async_binding(binding)?;
        let report = self.with_owned_async_cell(&binding.basis, |cell, admission| {
            cell.admit_conditional_owned_async_completion(
                admission,
                &binding.basis,
                &self.definition,
                binding.node(),
                raw,
            )
        })?;
        Ok(SignalOwnedAsyncCompletionAdmission::new(
            binding.clone(),
            report,
        ))
    }

    pub fn active_owned_async_request_count(
        &self,
        binding: &SignalOwnedAsyncSourceBinding,
    ) -> Result<usize, SignalConditionalServiceExecutionDenial> {
        self.require_owned_async_binding(binding)?;
        self.with_owned_async_cell(&binding.basis, |cell, admission| {
            cell.conditional_owned_async_active_request_count(
                admission,
                &binding.basis,
                &self.definition,
                binding.node(),
            )
        })
    }

    pub fn cancel_owned_async_request(
        &self,
        binding: &SignalOwnedAsyncSourceBinding,
        handle: crate::data::resource::ResourceRequestHandle,
    ) -> Result<ResourceCancellationReport, SignalConditionalServiceExecutionDenial> {
        self.require_owned_async_binding(binding)?;
        self.with_owned_async_cell(&binding.basis, |cell, admission| {
            cell.cancel_conditional_owned_async_request(
                admission,
                &binding.basis,
                &self.definition,
                binding.node(),
                handle,
                ResourceCancellationReason::HostRequested,
            )
        })
    }

    fn require_owned_async_binding(
        &self,
        binding: &SignalOwnedAsyncSourceBinding,
    ) -> Result<(), SignalConditionalServiceExecutionDenial> {
        if !Arc::ptr_eq(&self.authority, &binding.authority)
            || self.incarnation != binding.incarnation
            || !self.definition.matches(&binding.definition)
        {
            return Err(SignalConditionalServiceExecutionDenial::DefinitionMismatch);
        }
        Ok(())
    }

    fn with_owned_async_cell<Output>(
        &self,
        basis: &AdmittedSignalBranchBasis,
        operation: impl FnOnce(
            &crate::branch::owner_services::SignalBranchExecutionCell<
                crate::branch::owner_services::SignalBranchCellState<D, I, T>,
            >,
            &crate::branch::owner_services::SignalOwnerOperationAdmission<'_>,
        ) -> Result<Output, SignalConditionalServiceExecutionDenial>,
    ) -> Result<Output, SignalConditionalServiceExecutionDenial> {
        use SignalConditionalServiceExecutionDenial as Denial;
        let owner = SignalOwner::upgrade(&self.owner).map_err(Denial::OwnerUnavailable)?;
        let admission = owner
            .admit()
            .map_err(map_observation_admission_denial)
            .map_err(Denial::OwnerAdmission)?;
        let branch = basis.owner_branch_id();
        let cell = owner
            .lookup_cell(&admission, branch)
            .map_err(|denial| Denial::OwnerAdmission(map_basis_registry_denial(denial, branch)))?;
        if cell.incarnation() != self.incarnation {
            return Err(Denial::StaleBasisAdmission);
        }
        operation(&cell, &admission)
    }
}
