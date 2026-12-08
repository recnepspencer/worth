//! The undo custody fold: labels are bounded, a step is recorded once, a
//! workspace pins at most one redo tip, and each record reads back from its
//! frame.
use super::ledger::CustodyLedger;
use super::ledger_tests::{opened, record};
use super::record::CustodyRecord;
use super::undo_history::{HomeRedoTip, HomeUndoStep, HomeUndoStepLabel};
use super::HomeBranchCustodyDenial as Denial;
use worth_runtime_world::facade::PinId;

fn tip(commit: u64, pin: u64) -> HomeRedoTip {
    HomeRedoTip {
        tip_commit: commit,
        frontier_pin: PinId::from_retention_owner(pin),
    }
}

fn pinned(branch: u64, commit: u64, pin: u64) -> CustodyRecord {
    CustodyRecord::RedoTipPinned {
        branch,
        tip: tip(commit, pin),
    }
}

#[test]
fn a_label_is_one_to_256_bytes_without_control_characters() {
    assert_eq!(
        HomeUndoStepLabel::new("Edit Sketch Profile")
            .unwrap()
            .as_str(),
        "Edit Sketch Profile"
    );
    assert!(HomeUndoStepLabel::new("é".repeat(128)).is_ok());
    for refused in [String::new(), "x".repeat(257), "line\nbreak".to_owned()] {
        assert!(matches!(
            HomeUndoStepLabel::new(refused),
            Err(Denial::InvalidUndoLabel)
        ));
    }
}

#[test]
fn a_step_is_recorded_once_and_returns_to_an_earlier_commit() {
    let mut ledger = CustodyLedger::default();
    let group = HomeUndoStep {
        branch: 3,
        commit: 30,
        base: 10,
        label: Some(HomeUndoStepLabel::new("Edit Sketch").unwrap()),
    };
    record(&mut ledger, CustodyRecord::UndoStepRecorded(group.clone())).unwrap();
    assert_eq!(ledger.undo_history().step(30), Some(&group));
    assert_eq!(
        ledger.undo_history().step(10),
        None,
        "only the stepped commit"
    );
    assert!(ledger.holds(&CustodyRecord::UndoStepRecorded(group.clone())));

    let relabelled = HomeUndoStep {
        label: None,
        ..group
    };
    assert!(matches!(
        record(&mut ledger, CustodyRecord::UndoStepRecorded(relabelled)),
        Err(Denial::Malformed)
    ));
    let onto_itself = HomeUndoStep {
        branch: 3,
        commit: 31,
        base: 31,
        label: None,
    };
    assert!(matches!(
        record(&mut ledger, CustodyRecord::UndoStepRecorded(onto_itself)),
        Err(Denial::Malformed)
    ));
}

#[test]
fn a_workspace_pins_one_redo_tip_and_releasing_it_frees_the_pin() {
    let mut ledger = CustodyLedger::default();
    record(&mut ledger, pinned(3, 30, 7)).unwrap();
    assert_eq!(ledger.undo_history().redo_tip(3), Some(tip(30, 7)));
    assert!(ledger
        .active_frontier_pins()
        .contains(&PinId::from_retention_owner(7)));
    assert!(
        ledger.holds(&pinned(3, 30, 7)),
        "a retried pin is its success"
    );

    // A second tip on the same workspace, or a pin another record holds, refuses.
    assert!(matches!(
        record(&mut ledger, pinned(3, 40, 8)),
        Err(Denial::Malformed)
    ));
    assert!(matches!(
        record(&mut ledger, pinned(4, 40, 7)),
        Err(Denial::Malformed)
    ));
    record(&mut ledger, pinned(4, 40, 8)).unwrap();

    record(&mut ledger, CustodyRecord::RedoTipReleased { branch: 3 }).unwrap();
    assert_eq!(ledger.undo_history().redo_tip(3), None);
    assert!(!ledger
        .active_frontier_pins()
        .contains(&PinId::from_retention_owner(7)));
    assert!(matches!(
        record(&mut ledger, CustodyRecord::RedoTipReleased { branch: 3 }),
        Err(Denial::Malformed)
    ));
    assert_eq!(ledger.undo_history().redo_tip(4), Some(tip(40, 8)));
}

#[test]
fn a_review_cannot_reuse_a_redo_tip_pin() {
    let mut ledger = CustodyLedger::default();
    // `opened(_, 5)` names frontier pin 5.
    record(&mut ledger, pinned(3, 30, 5)).unwrap();
    assert!(matches!(
        record(&mut ledger, opened(0, 5)),
        Err(Denial::Malformed)
    ));
}

#[test]
fn adoption_cleanup_releases_only_the_observed_redo_pin() {
    use worth_foundational::facade::HomeIncarnation;
    use worth_runtime_world::facade::{
        HomeFrontierComponents, HomeRootManifest, PhysicalRootPointer,
    };
    use worth_store_application::VolatileHomeRetention;

    let custody = super::HomeBranchCustody::memory(
        super::ledger_tests::home(),
        VolatileHomeRetention::new(|| {
            let at = |position| PhysicalRootPointer::from_retention_owner(1, position);
            HomeRootManifest::seal(
                HomeIncarnation::initial(),
                1,
                HomeFrontierComponents {
                    native_root: at(1),
                    world_root: at(2),
                    signal_root: at(3),
                    product_map_root: at(4),
                },
                [0; 32],
            )
        }),
    );
    let funding = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(None),
        worth_execution::CancellationSource::new().token(),
        None,
    );
    let request = worth_execution::ExecutionRequest::serial(&funding);
    let observed = custody.pin_redo_tip(&request, 3, 30).unwrap();
    custody
        .release_observed_redo_tip(&request, 3, observed)
        .unwrap();
    assert_eq!(custody.redo_tip(3).unwrap(), None);

    // The old branch undoes again at the same tip while adoption's cleanup is pending.
    let newer = custody.pin_redo_tip(&request, 3, 30).unwrap();
    assert_ne!(newer.frontier_pin, observed.frontier_pin);
    custody
        .release_observed_redo_tip(&request, 3, observed)
        .unwrap();
    assert_eq!(custody.redo_tip(3).unwrap(), Some(newer));
}
