//! Read current truth first, then fault only the genuinely cold older journal body.
use super::{recovery::publish, transaction::fixture};
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
};
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_relational::facade::{
    durability::*, publication::PatchStreamPosition, runtime::RelationalRuntime,
    storage::RelationalStorageUnavailableCause as Cause,
};

mod source;
use source::Source;

fn cold_runtime(execution: &ExecutionRequest<'_, '_>) -> (RelationalRuntime, Arc<Source>) {
    let (runtime, contract) = fixture();
    let checkpoint = runtime
        .durability_authority()
        .native_checkpoint_with_policy(
            execution,
            execution.allocation_policy(),
            RelationalCheckpointArtifactPolicy::ExternalMembers {
                current_members: &[],
                source: None,
            },
        )
        .unwrap();
    // These courts exercise Journal export, so the two actual commits must
    // follow the selected checkpoint rather than be covered by it.
    publish(&runtime, execution, &contract);
    publish(&runtime, execution, &contract);
    let tail = runtime
        .durability()
        .canonical_commit_artifacts(execution)
        .map(Result::unwrap)
        .collect::<Vec<_>>();
    let commits = tail
        .iter()
        .map(|artifact| (artifact.position(), artifact.as_bytes().to_vec()))
        .collect();
    let source = Arc::new(Source::from_checkpoint(&checkpoint, commits));
    let recovery = RelationalDurableRecoverySource::new(
        Some(RelationalDurableCheckpointSource::new(
            checkpoint.covered_position().unwrap(),
            checkpoint.covered_branch_transitions().unwrap(),
            RelationalNativeCheckpoint::from_untrusted_bytes(checkpoint.bytes().to_vec()),
        )),
        tail,
        vec![],
        source.clone(),
    );
    let (mut target, _) = fixture();
    let plan = target
        .durability()
        .recovery_plan_from_source(
            execution,
            recovery,
            RecoveryVerificationMode::NormalRecoveryVerification,
        )
        .unwrap();
    target
        .durability_recovery()
        .recover(execution, plan)
        .unwrap();
    assert_eq!(
        source.reads.load(Ordering::SeqCst),
        0,
        "the older journal remains genuinely cold"
    );
    (target, source)
}

// The public artifact export owns the legacy-port bound and sticky damage.
// Use its existing typed conversion; checkpoint capture uses owned reads.
fn export_older(
    target: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<RelationalCanonicalCommitArtifact, RelationalNativeCheckpointCaptureDenial> {
    target
        .durability()
        .canonical_commit_artifacts(execution)
        .next()
        .expect("the real journal tail contains the older commit")
        .map_err(Into::into)
}

#[test]
fn a_retired_carried_frame_is_refused_without_poisoning_the_source() {
    let cancel = CancellationSource::new();
    let request = SerialRequest::from_memory(SerialMemoryBudget::new(None), cancel.token(), None);
    let execution = ExecutionRequest::serial(&request);
    let (target, source) = cold_runtime(&execution);
    let before = target.observe_branch(&target.main_branch_identity()).unwrap().0;
    source.fault.store(1, Ordering::SeqCst);
    for _ in 0..2 {
        let refusal = export_older(&target, &execution).unwrap_err();
        assert!(
            matches!(refusal, RelationalNativeCheckpointCaptureDenial::ArtifactFrame(
                RelationalCanonicalCommitArtifactFrameRefusal::UnsupportedVersion(reason)
            ) if reason.produced().get() == 13),
            "{refusal:?}"
        );
        assert_eq!(target.observe_branch(&target.main_branch_identity()).unwrap().0, before);
    }
    assert_eq!(source.reads.load(Ordering::SeqCst), 2);
}

#[test]
fn an_inflated_carried_frame_length_is_truncated_and_damage_stays_sticky() {
    let cancel = CancellationSource::new();
    let request = SerialRequest::from_memory(SerialMemoryBudget::new(None), cancel.token(), None);
    let execution = ExecutionRequest::serial(&request);
    let (target, source) = cold_runtime(&execution);
    source.fault.store(2, Ordering::SeqCst);
    let refusal = export_older(&target, &execution).unwrap_err();
    assert!(
        matches!(refusal, RelationalNativeCheckpointCaptureDenial::ArtifactFrame(
            RelationalCanonicalCommitArtifactFrameRefusal::TruncatedPayload { declared, available }
        ) if declared == (256 << 20) - 65 && available < declared),
        "{refusal:?}"
    );
    let refusal = export_older(&target, &execution).unwrap_err();
    assert!(
        matches!(refusal, RelationalNativeCheckpointCaptureDenial::Durability(ref error) if error.class == RecoveryFailureClass::ColdStorageUnavailable),
        "{refusal:?}"
    );
    assert_eq!(source.reads.load(Ordering::SeqCst), 1);
}

#[test]
fn a_carried_frame_with_a_damaged_seal_stays_refused() {
    let cancel = CancellationSource::new();
    let request = SerialRequest::from_memory(SerialMemoryBudget::new(None), cancel.token(), None);
    let execution = ExecutionRequest::serial(&request);
    let (target, source) = cold_runtime(&execution);
    source.fault.store(3, Ordering::SeqCst);
    let refusal = export_older(&target, &execution).unwrap_err();
    assert!(
        matches!(
            refusal,
            RelationalNativeCheckpointCaptureDenial::ArtifactFrame(
                RelationalCanonicalCommitArtifactFrameRefusal::SealMismatch
            )
        ),
        "{refusal:?}"
    );
    assert_eq!(source.reads.load(Ordering::SeqCst), 1);
    let refusal = export_older(&target, &execution).unwrap_err();
    assert!(
        matches!(refusal, RelationalNativeCheckpointCaptureDenial::Durability(ref error) if error.class == RecoveryFailureClass::ColdStorageUnavailable),
        "{refusal:?}"
    );
    assert_eq!(
        source.reads.load(Ordering::SeqCst),
        1,
        "proved damage stays sticky"
    );
}

#[test]
fn content_carried_export_reserves_the_certified_read_bound_before_the_port() {
    let cancel = CancellationSource::new();
    let request = SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(512 * 1024 * 1024)),
        cancel.token(),
        None,
    );
    let execution = ExecutionRequest::serial(&request);
    let (target, source) = cold_runtime(&execution);
    // A protected journal certifies the length before its owned read; only a
    // provider without one needs the whole bounded temporary reserved first.
    source.unprotected_journal.store(true, Ordering::SeqCst);
    let budget = SerialMemoryBudget::new(Some(64 * 1024 * 1024));
    let limited = SerialRequest::from_memory(budget.clone(), cancel.token(), None);
    let limited = ExecutionRequest::serial(&limited);
    let refusal = export_older(&target, &limited).unwrap_err();
    assert!(matches!(refusal, RelationalNativeCheckpointCaptureDenial::Request(worth_relational::facade::transactions::RelationalExecutionDenialCause::PolicyMemoryExhausted { requested: 268_435_456, .. })), "{refusal:?}");
    assert_eq!(source.reads.load(Ordering::SeqCst), 0);
    assert_eq!(budget.charged_memory_bytes(), 0);
}

#[test]
fn content_carried_export_reconstructs_exact_bytes_through_the_existing_checkpoint_grammar() {
    use sha2::{Digest, Sha256};
    let cancel = CancellationSource::new();
    let request = SerialRequest::from_memory(SerialMemoryBudget::new(None), cancel.token(), None);
    let execution = ExecutionRequest::serial(&request);
    let (target, source) = cold_runtime(&execution);
    let locators = source.locators();
    let checkpoint = target
        .durability_authority()
        .native_checkpoint_with_policy(
            &execution,
            execution.allocation_policy(),
            worth_relational::facade::durability::RelationalCheckpointArtifactPolicy::ExternalMembers {
                current_members: &locators,
                source: Some(source.clone()),
            },
        )
        .unwrap();
    assert_eq!(source.reads.load(Ordering::SeqCst), 1);
    let combined = Arc::new(source.with_checkpoint(&checkpoint));
    let (mut restored, _) = fixture();
    restored
        .durability_recovery()
        .restore_native_checkpoint(&execution, &checkpoint, combined)
        .unwrap();
    let mut independent = Sha256::new();
    independent.update(b"worth.native.content.v1\0");
    independent.update(super::expected::FRAME);
    let identity = worth_foundational::facade::ContentRefId(independent.finalize().into());
    let (_, basis) = restored
        .observe_branch(&restored.main_branch_identity())
        .unwrap();
    assert_eq!(
        basis
            .read_content(&execution, identity, super::transaction::FORMAT)
            .unwrap()
            .bytes(),
        super::expected::FRAME
    );
}
