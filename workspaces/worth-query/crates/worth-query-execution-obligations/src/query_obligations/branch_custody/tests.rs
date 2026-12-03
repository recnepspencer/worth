use super::*;
use std::num::NonZeroU64;
use worth_foundational::facade::{
    DurableWorldOwnerIdentity, ManagedCleanupObligationIdentity, WorldOwnerSlotIdentity,
};
use worth_query_execution_foundation::facade::domain_computation::managed_run_vocabulary::{
    WorthQueryManagedRunCleanupDisposition, WorthQueryManagedRunCleanupFailureKind,
    WorthQueryManagedRunTerminalKind, WorthQueryMutationCleanupFailureKind,
};

#[test]
fn managed_cleanup_release_ends_branch_custody() {
    let home = HomeIdentity::from_observed_bytes([23; 16]).unwrap();
    let owner =
        DurableWorldOwnerIdentity::from_recorded(home, WorldOwnerSlotIdentity::from_recorded(1));
    let branch = DurableProductBranchIncarnation::from_recorded(owner, 2);
    let identity = ManagedCleanupObligationIdentity::from_recorded(home, NonZeroU64::MIN);
    let mut ledger = QueryObligationLedger::empty(home);
    let mut generations = QueryObligationPublicationGenerations::from_journal(&ledger);
    let retained = ledger
        .prepare_scoped(
            QueryManagedCleanupRecord::Retain(QueryManagedCleanupObligation {
                identity,
                run: "original-run".into(),
                failure: WorthQueryMutationCleanupFailureKind::Native(
                    WorthQueryManagedRunCleanupFailureKind::ProviderMemoryRetained,
                ),
                original: None,
                release: None,
                cold_release: None,
            })
            .into(),
            Some(branch),
            &mut generations,
        )
        .unwrap();
    ledger.readmit(retained).unwrap();
    let release = ledger
        .prepare(
            QueryManagedCleanupRecord::Released {
                identity,
                release: QueryManagedCleanupRelease {
                    terminal: WorthQueryManagedRunTerminalKind::Failed,
                    disposition: WorthQueryManagedRunCleanupDisposition::CleanupComplete,
                },
            },
            &mut generations,
        )
        .unwrap();
    assert!(ledger.has_open_branch_obligations(branch, Some(&release), &[], |_| false, |_| false,));
    let staged = std::slice::from_ref(&release);
    assert!(ledger.has_open_branch_obligations(branch, None, staged, |_| false, |_| false,));
    assert!(!ledger.has_open_branch_obligations(branch, None, staged, |_| true, |_| false,));
    ledger.readmit(release).unwrap();
    assert!(!ledger.has_open_branch_obligations(branch, None, &[], |_| false, |_| false,));
}

fn occurrence(home: HomeIdentity) -> DurableProductBranchIncarnation {
    let slot = WorldOwnerSlotIdentity::from_recorded(1);
    let owner = DurableWorldOwnerIdentity::from_recorded(home, slot);
    DurableProductBranchIncarnation::from_recorded(owner, 2)
}

fn retained_run(identity: ManagedRunObligationIdentity) -> QueryObligationRecord {
    QueryManagedRunRecord::Retain(QueryManagedRunObligation {
        identity,
        logical_run: "run".into(),
        original_attempt: "attempt".into(),
        attempt: "attempt".into(),
        posture: QueryManagedRunPosture::Active,
        original: None,
        recovery: None,
        cold_release: None,
    })
    .into()
}

#[test]
fn a_staged_release_report_closes_a_durable_run_its_owner_left() {
    let home = HomeIdentity::from_observed_bytes([24; 16]).unwrap();
    let branch = occurrence(home);
    let identity = ManagedRunObligationIdentity::from_recorded(home, NonZeroU64::MIN);
    let mut ledger = QueryObligationLedger::empty(home);
    let mut generations = QueryObligationPublicationGenerations::from_journal(&ledger);
    let retain = retained_run(identity);
    let retained = ledger.prepare_scoped(retain, Some(branch), &mut generations);
    ledger.readmit(retained.unwrap()).unwrap();
    let mut handoff = |posture| {
        let record = QueryManagedRunRecord::Handoff {
            identity,
            posture,
            attempt: "attempt".into(),
        };
        ledger.prepare(record, &mut generations).unwrap()
    };
    let released = handoff(QueryManagedRunPosture::AdmissionReleased);
    let retaining = handoff(QueryManagedRunPosture::CleanupRequired {
        terminal: WorthQueryManagedRunTerminalKind::Failed,
        failure: WorthQueryManagedRunCleanupFailureKind::ProviderMemoryRetained,
    });
    let open = |staged: &QueryObligationFrame| {
        let staged = std::slice::from_ref(staged);
        ledger.has_open_branch_obligations(branch, None, staged, |_| false, |_| false)
    };
    assert!(!open(&released), "the owner reported its release");
    assert!(open(&retaining), "a run still holding resources stays open");
}

#[test]
fn an_unproven_run_retention_fences_until_its_owner_reports_release() {
    let home = HomeIdentity::from_observed_bytes([25; 16]).unwrap();
    let branch = occurrence(home);
    let identity = ManagedRunObligationIdentity::from_recorded(home, NonZeroU64::MIN);
    let ledger = QueryObligationLedger::empty(home);
    let mut generations = QueryObligationPublicationGenerations::from_journal(&ledger);
    let retain = retained_run(identity);
    let staged = [ledger
        .prepare_scoped(retain, Some(branch), &mut generations)
        .unwrap()];
    let open = |released: bool| {
        ledger.has_open_branch_obligations(branch, None, &staged, |_| false, |_| released)
    };
    assert!(open(false), "an active run fences its occurrence");
    assert!(!open(true), "a released run fences nothing");
}
