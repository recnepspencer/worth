//! Seals a co-committed aftermath fact into its commit's evidence at publication.
//!
//! Evidence outlives its commit's history, so the exact committed relation is
//! read once, at the published basis, and replay answers from the sealed copy
//! instead of a Relational read that history retirement may since have made
//! unreachable.

use super::stops::{failure, snapshot_capacity_failure};
use super::WorthQueryPendingApplicationPublication;
use crate::domain_computation::primary_graph::provider::aftermath_read_denial::WorthQueryAftermathCausalityReadDenial;
use crate::domain_computation::primary_graph::provider::WorthQueryPrimaryGraphProvider;
use crate::domain_computation::WorthQueryProviderSessionFailure;

pub(super) fn seal(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    provider: &WorthQueryPrimaryGraphProvider,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    pending: &mut WorthQueryPendingApplicationPublication,
    after: &worth_relational::facade::snapshots::SnapshotHandle,
) -> Result<(), WorthQueryProviderSessionFailure> {
    let Some(root) = pending.application_root() else {
        return Ok(());
    };
    let Some(relation) = root.attempt.aftermath_causality().cloned() else {
        return Ok(());
    };
    if root.application.aftermath_causality().is_some() {
        return Ok(());
    }
    let outcome_identity = root.outcome_identity;
    let commit_reference = root.application.commit_reference().clone();
    provider.fault_port.aftermath_ready_for_sealing();
    let committed = provider
        .resolve_aftermath_causality_in_snapshot(
            execution,
            runtime,
            &pending.next_basis,
            after,
            &relation,
            Some(outcome_identity),
        )
        .map_err(sealing_denial)?
        .filter(|committed| committed.child() == &commit_reference)
        .ok_or_else(|| failure("published commit does not carry its aftermath causality"))?;
    pending
        .application_root_mut()
        .expect("pending application retains its evidence until cutover")
        .application
        .seal_aftermath_causality(committed);
    Ok(())
}

fn sealing_denial(
    denial: WorthQueryAftermathCausalityReadDenial,
) -> WorthQueryProviderSessionFailure {
    match denial {
            WorthQueryAftermathCausalityReadDenial::ExecutionDenied(stop) => WorthQueryProviderSessionFailure::checked_read_stopped(stop,
                crate::domain_computation::WorthQueryProviderSessionProtocolStage::Commit,
                "request stopped during aftermath sealing")
                .with_recovery_posture(crate::domain_computation::WorthQueryProviderSessionRecoveryPosture::RecoveryRequired),
            WorthQueryAftermathCausalityReadDenial::ActiveSnapshotCapacityExhausted { .. } => {
                snapshot_capacity_failure("aftermath causality could not be read at publication")
            }
            _ => failure("aftermath causality could not be read at publication"),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checked_aftermath_stop_keeps_recovery_custody_by_value() {
        use crate::domain_computation::primary_graph::WorthQueryManagedComputationResourceDenial as Resource;
        use crate::domain_computation::{
            WorthQueryProviderSessionControlStopKind as Control,
            WorthQueryProviderSessionDenialKind as Kind,
            WorthQueryProviderSessionRecoveryPosture as Posture,
        };
        for stop in [
            Err(Control::Cancelled),
            Ok(Kind::ExecutionResource {
                denial: Resource::WorkExhausted,
                partition_identity: None,
                policy_ancestor: None,
            }),
        ] {
            let failure = sealing_denial(WorthQueryAftermathCausalityReadDenial::ExecutionDenied(
                stop,
            ));
            assert_eq!(failure.checked_read_stop(), Some(stop));
            assert_eq!(failure.recovery_posture(), Posture::RecoveryRequired);
            assert_eq!(
                failure.stage(),
                crate::domain_computation::WorthQueryProviderSessionProtocolStage::Commit
            );
        }
    }
}
