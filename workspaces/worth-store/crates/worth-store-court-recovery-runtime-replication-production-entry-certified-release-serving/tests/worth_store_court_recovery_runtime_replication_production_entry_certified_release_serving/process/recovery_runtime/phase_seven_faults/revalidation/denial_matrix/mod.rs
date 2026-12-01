//! Each row reaches cleanup's own byte-exact revalidation (`window.rs`):
//! checkpoint rows change the checkpoint after Store's residue gate, the WAL
//! row changes the candidate before `finish`. Nothing is restored, so the
//! candidate surviving proves cleanup did not delete it.

use worth_store::physical_runtime::PhysicalRecoverySelectedRejoinMismatch as Mismatch;
use {
    crate::phase_seven_faults::revalidation::current_checkpoint_bytes,
    crate::phase_seven_faults::world::cleanup_world,
    crate::phase_seven_faults::world::empty_fault_schedule,
    crate::phase_seven_faults::world::reopen_with_schedule,
};
use {
    crate::revalidation::window::append_byte,
    crate::revalidation::window::checkpoint_path,
    crate::revalidation::window::deferred_cleanup,
    crate::revalidation::window::finish_changed_before_revalidation,
    crate::revalidation::window::flip_first_byte,
    crate::revalidation::window::rejoin_denied,
    crate::revalidation::window::{checkpoint_past_ceiling, selected_media_mismatch},
};

#[test]
fn missing_checkpoint_retains_the_exact_failed_first_read() {
    let world = cleanup_world("cleanup-checkpoint-read-failure");
    let candidate = world.oldest_wal();
    let reopened = reopen_with_schedule(&world.root, empty_fault_schedule());
    let checkpoint = checkpoint_path(&world.root);
    let indeterminate = rejoin_denied(
        finish_changed_before_revalidation(reopened, move || {
            std::fs::remove_file(checkpoint).unwrap();
        }),
        selected_media_mismatch(Mismatch::MissingCheckpoint),
    );
    let evidence = deferred_cleanup(&indeterminate);
    let [worth_store_recovery_runtime::RecoveryCleanupDeferralEvidence::DeniedBeforeEffect {
        denial,
        ..
    }] = evidence.deferrals()
    else {
        panic!("one exact checkpoint read failure")
    };
    assert!(matches!(
        denial.kind(),
        worth_store::physical_runtime::PhysicalRecoveryCleanupRemovalDenialKind::Media(
            worth_store::physical_runtime::RecoveryCleanupRemovalDenialCause::Revalidation(
                worth_store::physical_runtime::RecoveryCleanupArtifactRevalidationDenial::CheckpointRead(_)
            )
        )
    ));
    let progress = denial.physical().unwrap().revalidation();
    assert_eq!(progress.reads_attempted(), 1);
    assert_eq!(progress.reads_completed(), 0);
    assert_eq!(progress.bytes_read(), 0);
    assert_eq!(evidence.counters().artifact_revalidation_read_failures, 1);
    assert!(candidate.exists());
    assert!(evidence.performed_removals().is_empty());
}

#[test]
fn oversized_checkpoint_retains_the_exact_length_mismatch() {
    let world = cleanup_world("cleanup-checkpoint-length-mismatch");
    let candidate = world.oldest_wal();
    let reopened = reopen_with_schedule(&world.root, empty_fault_schedule());
    let expected = current_checkpoint_bytes(&world.root);
    let checkpoint = checkpoint_path(&world.root);
    let indeterminate = rejoin_denied(
        finish_changed_before_revalidation(reopened, move || append_byte(&checkpoint)),
        checkpoint_past_ceiling(expected),
    );
    let evidence = deferred_cleanup(&indeterminate);
    let [worth_store_recovery_runtime::RecoveryCleanupDeferralEvidence::DeniedBeforeEffect {
        denial,
        ..
    }] = evidence.deferrals()
    else {
        panic!("one exact checkpoint length mismatch")
    };
    assert!(matches!(
        denial.kind(),
        worth_store::physical_runtime::PhysicalRecoveryCleanupRemovalDenialKind::Media(
            worth_store::physical_runtime::RecoveryCleanupRemovalDenialCause::Revalidation(
                worth_store::physical_runtime::RecoveryCleanupArtifactRevalidationDenial::CheckpointLengthMismatch {
                    expected_bytes,
                    observed_bytes,
                }
            )
        ) if *expected_bytes == expected && *observed_bytes == expected + 1
    ));
    let progress = denial.physical().unwrap().revalidation();
    assert_eq!(progress.reads_attempted(), 1);
    assert_eq!(progress.reads_completed(), 1);
    assert_eq!(progress.bytes_read(), expected + 1);
    assert_eq!(evidence.counters().artifact_revalidation_mismatches, 1);
    assert!(candidate.exists());
    assert!(evidence.performed_removals().is_empty());
}

#[test]
fn malformed_checkpoint_retains_the_exact_digest_denial() {
    let world = cleanup_world("cleanup-checkpoint-decode-denial");
    let candidate = world.oldest_wal();
    let reopened = reopen_with_schedule(&world.root, empty_fault_schedule());
    let expected = current_checkpoint_bytes(&world.root);
    let checkpoint = checkpoint_path(&world.root);
    let indeterminate = rejoin_denied(
        finish_changed_before_revalidation(reopened, move || flip_first_byte(&checkpoint)),
        selected_media_mismatch(Mismatch::CheckpointBinding),
    );
    let evidence = deferred_cleanup(&indeterminate);
    let [worth_store_recovery_runtime::RecoveryCleanupDeferralEvidence::DeniedBeforeEffect {
        denial,
        ..
    }] = evidence.deferrals()
    else {
        panic!("one exact checkpoint digest denial")
    };
    assert!(matches!(
        denial.kind(),
        worth_store::physical_runtime::PhysicalRecoveryCleanupRemovalDenialKind::Media(
            worth_store::physical_runtime::RecoveryCleanupRemovalDenialCause::Revalidation(
                worth_store::physical_runtime::RecoveryCleanupArtifactRevalidationDenial::CheckpointDigestMismatch { .. }
            )
        )
    ));
    let progress = denial.physical().unwrap().revalidation();
    assert_eq!(progress.reads_attempted(), 1);
    assert_eq!(progress.reads_completed(), 1);
    assert_eq!(progress.bytes_read(), expected);
    assert_eq!(evidence.counters().artifact_revalidation_mismatches, 1);
    assert!(candidate.exists());
    assert!(evidence.performed_removals().is_empty());
}

#[test]
fn oversized_wal_retains_the_checkpoint_prefix_and_wal_length_mismatch() {
    let world = cleanup_world("cleanup-wal-length-mismatch");
    let candidate = world.oldest_wal();
    let expected_wal = std::fs::metadata(&candidate).unwrap().len();
    let expected_checkpoint = current_checkpoint_bytes(&world.root);
    let reopened = reopen_with_schedule(&world.root, empty_fault_schedule());
    append_byte(&candidate);
    let indeterminate = rejoin_denied(
        reopened.finish(),
        selected_media_mismatch(Mismatch::WalFate),
    );
    let evidence = deferred_cleanup(&indeterminate);
    let [worth_store_recovery_runtime::RecoveryCleanupDeferralEvidence::DeniedBeforeEffect {
        denial,
        ..
    }] = evidence.deferrals()
    else {
        panic!("one exact WAL length mismatch")
    };
    assert!(matches!(
        denial.kind(),
        worth_store::physical_runtime::PhysicalRecoveryCleanupRemovalDenialKind::Media(
            worth_store::physical_runtime::RecoveryCleanupRemovalDenialCause::Revalidation(
                worth_store::physical_runtime::RecoveryCleanupArtifactRevalidationDenial::LengthMismatch {
                    expected_bytes,
                    observed_bytes,
                }
            )
        ) if *expected_bytes == expected_wal && *observed_bytes == expected_wal + 1
    ));
    let progress = denial.physical().unwrap().revalidation();
    assert_eq!(progress.reads_attempted(), 2);
    assert_eq!(progress.reads_completed(), 2);
    assert_eq!(
        progress.bytes_read(),
        expected_checkpoint + expected_wal + 1
    );
    assert_eq!(evidence.counters().artifact_revalidation_mismatches, 1);
    assert!(candidate.exists());
    assert!(evidence.performed_removals().is_empty());
}
