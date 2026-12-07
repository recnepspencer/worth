use worth_proof::TransitionOutcome;
mod open_serving;
use open_serving::{initialize_serving, open_serving, ServingAdmission};
mod clean_custody;
#[path = "transition/recovered_custody.rs"]
mod recovered_custody;
mod recovered_residency;

use crate::physical_runtime::MediaOwnedPhysicalRuntime;

use super::super::{
    admission::bootstrap::BootstrapTransitionFailure, PhysicalRecordInitialization,
    PhysicalRecordOpen, RecordBootstrapFailure, RecordServingAdmissionInspectionRequired,
    RecordServingAdmissionRebindRequired, RecordServingAdmissionStale, RecordServingRebindReason,
    RecordStoreInitializationDenial, RecordStoreInitializationOutcome, RecordStoreOpenDenial,
    RecordStoreOpenOutcome,
};
use super::{initialization, open as record_open};

pub(in crate::physical_runtime) fn initialize(
    runtime: MediaOwnedPhysicalRuntime,
    request: PhysicalRecordInitialization,
) -> RecordStoreInitializationOutcome {
    let PhysicalRecordInitialization {
        journal_registry,
        read_protection,
        format,
        placement,
        access,
        residency: residency_policy,
        work_profile,
        durability,
    } = request;
    if !residency_policy.matches_format(format) {
        return TransitionOutcome::denied(RecordStoreInitializationDenial::new(
            runtime,
            super::super::RecordBootstrapDenial::ResidencyPolicyFormatMismatch {
                configured: format.declaration(),
                admitted: residency_policy.record_format(),
            },
        ))
        .into();
    }
    if let Err(reason) = runtime.enforce_storage_budget(access, &residency_policy, &durability) {
        return TransitionOutcome::denied(RecordStoreInitializationDenial::new(runtime, reason))
            .into();
    }
    let read_protection =
        match crate::physical_runtime::stability::PhysicalReadProtectionOwner::admit(
            read_protection,
            runtime.runtime_identity(),
            runtime.lifecycle_state(),
        ) {
            Ok(owner) => owner,
            Err(reason) => {
                return TransitionOutcome::denied(RecordStoreInitializationDenial::new(
                    runtime,
                    super::super::RecordBootstrapDenial::ReadProtectionUnavailable(reason),
                ))
                .into()
            }
        };
    let durability = match crate::physical_runtime::durability::bind_policy_to_runtime(
        durability,
        runtime.record_serving_media(),
        runtime.runtime_identity(),
    ) {
        Ok(owner) => owner,
        Err(reason) => {
            return TransitionOutcome::rebind_required(RecordServingAdmissionRebindRequired::new(
                runtime,
                durability_rebind_reason(reason),
            ))
            .into()
        }
    };
    let residency = match crate::physical_runtime::instance::PhysicalResidencyOwner::admit(
        runtime.store_identity(),
        residency_policy,
    ) {
        Ok(owner) => owner,
        Err(reason) => {
            return TransitionOutcome::denied(RecordStoreInitializationDenial::new(
                runtime,
                super::super::RecordBootstrapDenial::from_residency(reason),
            ))
            .into();
        }
    };
    let frame_ports = residency.ports().clone();
    let bootstrap_allocation =
        match bootstrap_allocation(&frame_ports, residency.available_recovery_operation_bytes()) {
            Ok(allocation) => allocation,
            Err(reason) => {
                return TransitionOutcome::denied(RecordStoreInitializationDenial::new(
                    runtime, reason,
                ))
                .into();
            }
        };
    let bootstrap =
        match initialization::initialize(runtime.record_serving_media(), format, placement, access)
        {
            Ok(bootstrap) => bootstrap,
            Err(BootstrapTransitionFailure::Denied(reason)) => {
                return TransitionOutcome::denied(RecordStoreInitializationDenial::new(
                    runtime, reason,
                ))
                .into();
            }
            Err(BootstrapTransitionFailure::Failed(cause)) => {
                return initialization_failed(runtime, cause)
            }
            Err(BootstrapTransitionFailure::Stale(reason)) => {
                return initialization_failed(
                    runtime,
                    RecordBootstrapFailure::PublishedRootStale(reason),
                );
            }
            Err(BootstrapTransitionFailure::RebindRequired(reason)) => {
                return initialization_failed(
                    runtime,
                    RecordBootstrapFailure::PublishedRootRebindRequired(reason),
                );
            }
        };
    match record_open::load_current_root(
        runtime.record_serving_media(),
        frame_ports.loader(),
        &bootstrap_allocation,
        bootstrap,
        runtime.lifecycle_state(),
        crate::physical_runtime::PhysicalRootProtocolRoute::Initialization,
        runtime.root_protocol_counter_cells(),
        frame_ports.resident_integrity_counter_cells(),
        false,
    ) {
        Ok(state) => {
            drop(bootstrap_allocation);
            initialize_serving(ServingAdmission {
                journal_registry,
                runtime,
                state,
                residency,
                work_profile,
                durability,
                read_protection,
            })
        }
        Err(BootstrapTransitionFailure::Denied(reason)) => initialization_failed(
            runtime,
            RecordBootstrapFailure::PublishedRootReadmission(reason),
        ),
        Err(BootstrapTransitionFailure::Stale(reason)) => {
            initialization_failed(runtime, RecordBootstrapFailure::PublishedRootStale(reason))
        }
        Err(BootstrapTransitionFailure::RebindRequired(reason)) => initialization_failed(
            runtime,
            RecordBootstrapFailure::PublishedRootRebindRequired(reason),
        ),
        Err(BootstrapTransitionFailure::Failed(cause)) => initialization_failed(runtime, cause),
    }
}

pub(in crate::physical_runtime) fn open(
    runtime: MediaOwnedPhysicalRuntime,
    request: PhysicalRecordOpen,
    mut recovery: Option<&mut crate::physical_runtime::recovery::RecoveryOpen>,
) -> RecordStoreOpenOutcome {
    let PhysicalRecordOpen {
        recovered_checkpoint_custody,
        journal_registry,
        read_protection,
        format,
        access,
        residency: residency_policy,
        work_profile,
        durability,
    } = request;
    if !residency_policy.matches_format(format) {
        return TransitionOutcome::denied(RecordStoreOpenDenial::new(
            runtime,
            super::super::RecordBootstrapDenial::ResidencyPolicyFormatMismatch {
                configured: format.declaration(),
                admitted: residency_policy.record_format(),
            },
        ))
        .into();
    }
    if let Err(reason) = runtime.enforce_storage_budget(access, &residency_policy, &durability) {
        return TransitionOutcome::denied(RecordStoreOpenDenial::new(runtime, reason)).into();
    }
    let (residency, recovered_checkpoint_custody) = match recovered_residency::admit(
        recovered_checkpoint_custody,
        runtime.store_identity(),
        residency_policy,
    ) {
        Ok(parts) => parts,
        Err(reason) => {
            return TransitionOutcome::denied(RecordStoreOpenDenial::new(runtime, reason)).into()
        }
    };
    let read_protection =
        match crate::physical_runtime::stability::PhysicalReadProtectionOwner::admit(
            read_protection,
            runtime.runtime_identity(),
            runtime.lifecycle_state(),
        ) {
            Ok(owner) => owner,
            Err(reason) => {
                return TransitionOutcome::denied(RecordStoreOpenDenial::new(
                    runtime,
                    super::super::RecordBootstrapDenial::ReadProtectionUnavailable(reason),
                ))
                .into()
            }
        };
    let durability = match crate::physical_runtime::durability::bind_policy_to_runtime(
        durability,
        runtime.record_serving_media(),
        runtime.runtime_identity(),
    ) {
        Ok(owner) => owner,
        Err(reason) => {
            return TransitionOutcome::rebind_required(RecordServingAdmissionRebindRequired::new(
                runtime,
                durability_rebind_reason(reason),
            ))
            .into()
        }
    };
    let frame_ports = residency.ports().clone();
    let mut bootstrap_allocation =
        match bootstrap_allocation(&frame_ports, residency.available_recovery_operation_bytes()) {
            Ok(allocation) => allocation,
            Err(reason) => {
                return TransitionOutcome::denied(RecordStoreOpenDenial::new(runtime, reason))
                    .into();
            }
        };
    let bootstrap = match record_open::open(
        runtime.record_serving_media(),
        frame_ports.loader(),
        &bootstrap_allocation,
        format,
        access,
        runtime.lifecycle_state(),
        frame_ports.resident_integrity_counter_cells(),
    ) {
        Ok(bootstrap) => bootstrap,
        Err(failure) => return open_failure(runtime, failure),
    };
    if let Some(recovery) = &mut recovery {
        recovery.expect_publication(bootstrap.current_root.generation().get());
    }
    match record_open::load_current_root(
        runtime.record_serving_media(),
        frame_ports.loader(),
        &bootstrap_allocation,
        bootstrap,
        runtime.lifecycle_state(),
        crate::physical_runtime::PhysicalRootProtocolRoute::OrdinaryOpen,
        runtime.root_protocol_counter_cells(),
        frame_ports.resident_integrity_counter_cells(),
        recovery.is_some(),
    ) {
        Ok(state) => {
            let checkpoint = crate::physical_runtime::durability::reopen_binding_compaction(
                runtime.record_serving_media(),
            );
            if let (Some(recovery), Ok(checkpoint)) = (&mut recovery, &checkpoint) {
                match crate::physical_runtime::recovery::release_checkpoint::ReleaseCheckpoint::select(checkpoint, &state) {
                    Ok(selected) => recovery.release_checkpoint = selected,
                    Err(reason) => return TransitionOutcome::denied(RecordStoreOpenDenial::new(runtime, reason)).into(),
                }
            }
            let candidate =
                clean_custody::prepare(recovered_checkpoint_custody.is_some(), &checkpoint, &state);
            let recovered = match recovered_custody::prepare(
                recovered_checkpoint_custody,
                candidate,
                &runtime,
                &state,
                &residency,
                &mut bootstrap_allocation,
                recovery.as_deref(),
            ) {
                Ok(prepared) => prepared,
                Err(reason) => {
                    return TransitionOutcome::denied(RecordStoreOpenDenial::new(runtime, reason))
                        .into()
                }
            };
            drop(bootstrap_allocation);
            open_serving(
                ServingAdmission {
                    journal_registry,
                    runtime,
                    state,
                    residency,
                    work_profile,
                    durability,
                    read_protection,
                },
                crate::physical_runtime::instance::OpenedCheckpointCustody {
                    checkpoint,
                    candidate,
                    recovered,
                },
                recovery,
            )
        }
        Err(failure) => open_failure(runtime, failure),
    }
}

fn bootstrap_allocation(
    frame_ports: &super::super::residency::frame_ports::RecordFramePorts,
    admitted_bytes: u64,
) -> Result<worth_store_buffer_pool::OperationAllocationGrant, super::super::RecordBootstrapDenial>
{
    let bytes = std::num::NonZeroU64::new(admitted_bytes).ok_or_else(|| {
        super::super::RecordBootstrapDenial::from_residency(
            worth_store_buffer_pool::PhysicalResidencyDenial::AllocationFailed,
        )
    })?;
    frame_ports
        .begin_operation(
            worth_store_buffer_pool::PhysicalOperationAllocationScope::Recovery,
            bytes,
        )
        .map_err(super::super::RecordBootstrapDenial::from_residency)
}

fn durability_rebind_reason(
    reason: crate::physical_runtime::durability::PhysicalDurabilityRuntimeRebind,
) -> RecordServingRebindReason {
    match reason {
        crate::physical_runtime::durability::PhysicalDurabilityRuntimeRebind::StoreIdentityMismatch => {
            RecordServingRebindReason::PhysicalDurabilityStoreMismatch
        }
        crate::physical_runtime::durability::PhysicalDurabilityRuntimeRebind::AdmissionBasisMismatch => {
            RecordServingRebindReason::PhysicalDurabilityAdmissionBasisMismatch
        }
    }
}

fn open_failure(
    runtime: MediaOwnedPhysicalRuntime,
    failure: BootstrapTransitionFailure,
) -> RecordStoreOpenOutcome {
    match failure {
        BootstrapTransitionFailure::Denied(reason) => {
            TransitionOutcome::denied(RecordStoreOpenDenial::new(runtime, reason)).into()
        }
        BootstrapTransitionFailure::Stale(reason) => {
            TransitionOutcome::stale(RecordServingAdmissionStale::new(runtime, reason)).into()
        }
        BootstrapTransitionFailure::RebindRequired(reason) => TransitionOutcome::rebind_required(
            RecordServingAdmissionRebindRequired::new(runtime, reason),
        )
        .into(),
        BootstrapTransitionFailure::Failed(cause) => {
            let identity = runtime.runtime_identity();
            TransitionOutcome::failed(RecordServingAdmissionInspectionRequired::new(
                identity,
                runtime.abort(),
                cause,
            ))
            .into()
        }
    }
}

fn initialization_failed(
    runtime: MediaOwnedPhysicalRuntime,
    cause: RecordBootstrapFailure,
) -> RecordStoreInitializationOutcome {
    let identity = runtime.runtime_identity();
    TransitionOutcome::failed(RecordServingAdmissionInspectionRequired::new(
        identity,
        runtime.abort(),
        cause,
    ))
    .into()
}
