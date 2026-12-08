//! Verify whether the Store reopens after an injected fault or needs inspection.
use super::super::super::opening;
use super::super::oracle_verifier::{
    open_dir, prepare_prefix, verify_opened, ReferenceSnapshots, PREFIX_VAL,
};
use super::super::{build_id, RestorableHome, BUILD_PRIMARY};
use std::path::Path;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_execution::ExecutionRequest;
use worth_query_host::facade::WorthQueryApplicationHomeLocation as Location;
use worth_query_testkit_application_oracle::facade::host_observation::{
    self, adversarial_verdict::RecoveredPrefix, opening::PlacementOpenConfig, requests,
};
use worth_store_application::{
    ApplicationHomeOpenRefusal as StoreRefusal, RecoveryCheckpointReason, RecoveryFailureKind,
    RecoveryWorkReason, RefusalDisposition,
};

pub(in super::super) fn verify_after_fault(
    location: &Path,
    reference: &ReferenceSnapshots,
    execution: &ExecutionRequest<'_, '_>,
    label: &str,
) -> RecoveredPrefix {
    verify_fault_open(location, reference, execution, label, false)
        .expect("mutation media faults must recover to the oracle")
}

pub(in super::super) fn verify_after_checkpoint_reclamation_fault(
    location: &Path,
    reference: &ReferenceSnapshots,
    execution: &ExecutionRequest<'_, '_>,
    label: &str,
) -> Option<RecoveredPrefix> {
    verify_fault_open(location, reference, execution, label, true)
}

fn verify_fault_open(
    location: &Path,
    reference: &ReferenceSnapshots,
    execution: &ExecutionRequest<'_, '_>,
    label: &str,
    allow_unproved_wal_reclamation: bool,
) -> Option<RecoveredPrefix> {
    let contacts = Arc::new(AtomicUsize::new(0));
    let initialized = Arc::new(AtomicUsize::new(0));
    let outcome = host_observation::opening::try_open_with_placement(
        PlacementOpenConfig {
            location: Location::Directory(location.to_path_buf()),
            build: build_id(BUILD_PRIMARY),
            initialized: initialized.clone(),
            contacts: contacts.clone(),
            placement: None,
            limits: Default::default(),
        },
        execution,
    );
    match outcome {
        Ok((home, _)) => Some(verify_opened(
            (location, BUILD_PRIMARY),
            (home, contacts),
            reference,
            execution,
            label,
        )),
        Err(refused) => {
            assert!(
                allow_unproved_wal_reclamation
                    && matches!(
                        refused.phase().physical_denial(),
                        Some(StoreRefusal::Physical(refusal))
                            if refusal.recovery_effects() == Some(0)
                            && refusal.recovery_failure().is_some_and(|report| {
                                report.disposition == RefusalDisposition::MediaOrIntegrityFault
                                    && matches!(
                                        report.kind,
                                        RecoveryFailureKind::CorruptCheckpointOrManifest {
                                            reason: RecoveryCheckpointReason::Work(
                                                RecoveryWorkReason::UnresolvedObligation {
                                                    family: worth_store::physical_runtime::PhysicalWorkOperationFamily::WalReclamation,
                                                    target: worth_store::physical_runtime::PhysicalWorkRecoveryTarget::WalSegmentReclamation { .. },
                                                }
                                            ),
                                            ..
                                        }
                                    )
                            })
                    ),
                "{label}: unexpected recovery refusal: {refused:?}"
            );
            assert_eq!(
                contacts.load(Ordering::SeqCst),
                0,
                "{label}: refused handler contacts"
            );
            assert_eq!(
                initialized.load(Ordering::SeqCst),
                0,
                "{label}: refused initialization"
            );
            None
        }
    }
}

#[test]
fn unrecoverable_media_damage_refuses_host_open_before_service() {
    let req = opening::serial();
    let execution = ExecutionRequest::serial(&req);

    // Prepare one sealed fixture and restore it cleanly for each control/damage case.
    let saved = RestorableHome::prepare(|loc| prepare_prefix(loc, &execution));
    let (healthy, _) = open_dir(
        saved.location(),
        None,
        Arc::new(AtomicUsize::new(0)),
        &execution,
    );
    assert_eq!(requests::balance(healthy.runtime()), PREFIX_VAL);
    healthy.close(&execution).unwrap().reclaim();

    let damage_cases: [(&[u8], usize, &str, fn(&StoreRefusal) -> bool); 3] = [
        (b"WSRHOME1", 16, "descriptor WSRHOME1", |c| {
            matches!(c, StoreRefusal::Descriptor(_))
        }),
        (b"WAPHCKP1", 16, "checkpoint WAPHCKP1", |c| {
            matches!(c, StoreRefusal::Checkpoint(_))
        }),
        (
            crate::open_refusals::ARTIFACT_MAGIC,
            64,
            "artifact WRTHRCCA",
            |c| matches!(c, StoreRefusal::Relational(_)),
        ),
    ];
    for (magic, offset, label, matcher) in damage_cases {
        let (refused, contacts) = corrupt_and_expect_refusal(&saved, magic, offset, &execution);
        assert_eq!(contacts, 0, "refused {label} open never runs handlers");
        assert_frame_damage_refusal(&refused, label, matcher);
    }
}

type OpenRefused = worth_query_host::facade::WorthQueryApplicationHomeOpenRefused<
    worth_query_testkit_host::facade::host::application_home::schema::HomeIdentitySchema,
    worth_query_testkit_host::facade::host::application_home::HomeProgram,
>;

fn assert_frame_damage_refusal(
    refused: &OpenRefused,
    label: &str,
    frame_match: impl FnOnce(&worth_store_application::ApplicationHomeOpenRefusal) -> bool,
) {
    use worth_store_application::{
        ApplicationHomeOpenRefusal as StoreRefusal, ApplicationHomePhysicalRefusalKind as Kind,
        ApplicationHomePhysicalStage as Stage, RecoveryFailureKind, RefusalDisposition,
    };
    let ok = match refused.phase().physical_denial() {
        Some(cause) if frame_match(cause) => true,
        Some(StoreRefusal::Physical(p)) => {
            p.stage() == Stage::Recovery
                && p.kind() == Kind::PhysicalStep
                && p.recovery_effects() == Some(0)
                && p.recovery_failure().is_some_and(|failure| {
                    failure.disposition == RefusalDisposition::MediaOrIntegrityFault
                        && matches!(
                            failure.kind,
                            RecoveryFailureKind::CorruptRootSelector { .. }
                                | RecoveryFailureKind::CorruptCheckpointOrManifest { .. }
                                | RecoveryFailureKind::CorruptWalTail { .. }
                        )
                })
        }
        _ => false,
    };
    assert!(
        ok,
        "damaged {label} refused with unexpected cause: {refused:?}"
    );
}

fn corrupt_and_expect_refusal(
    saved: &RestorableHome,
    magic: &[u8],
    offset: usize,
    execution: &ExecutionRequest<'_, '_>,
) -> (OpenRefused, usize) {
    saved.restore();
    let home = saved.location().to_path_buf();
    let flipped = crate::open_refusals::flip_after(&home, magic, offset, &|_| true);
    assert!(
        flipped > 0,
        "closed Home must persist {:?} frame",
        String::from_utf8_lossy(magic)
    );
    let contacts = Arc::new(AtomicUsize::new(0));
    let outcome = host_observation::opening::try_open_with_placement(
        PlacementOpenConfig {
            location: Location::Directory(home),
            build: build_id(BUILD_PRIMARY),
            initialized: Arc::new(AtomicUsize::new(0)),
            contacts: contacts.clone(),
            placement: None,
            limits: Default::default(),
        },
        execution,
    );
    let refused = match outcome {
        Ok(_) => panic!(
            "damaged {:?} frame must refuse open before service",
            String::from_utf8_lossy(magic)
        ),
        Err(refused) => refused,
    };
    (refused, contacts.load(Ordering::SeqCst))
}
