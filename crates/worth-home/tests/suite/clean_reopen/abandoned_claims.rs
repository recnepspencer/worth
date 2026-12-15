//! A claim the previous process held is dead from the moment a clean
//! image opens, before the deferred incarnation is logged: the deadline
//! reads, the census and the driver all treat it as due now.
use std::panic::{catch_unwind, AssertUnwindSafe};

use worth_home::Dispatch;
use worth_relational::{DriverOutcome, EffectState, ReconcileOutcome};
use worth_value::Timestamp;

use super::*;
use crate::suite::actuator_recovery::Adapter;
use crate::suite::effect_ledger::enqueue;

#[test]
fn a_claim_abandoned_by_the_previous_process_is_due_before_activation() {
    let disk = RamDisk::new();
    let home = open(&disk, schema(), &clock());
    let id = enqueue(&home, 1);
    let dying = Adapter(
        |_: &Dispatch<'_>| -> DriverOutcome {
            disk.crash();
            panic!("power loss after the claim is durable")
        },
        |_: &worth_home::Probe<'_>| ReconcileOutcome::Confirmed,
    );
    assert!(catch_unwind(AssertUnwindSafe(|| home.drive_effects(&dying, 1))).is_err());
    drop(home);
    let (home, report) = reopen(&disk);
    assert!(!report.writer_active);
    assert!(matches!(
        home.effect(id).unwrap().state(),
        EffectState::InFlight { .. }
    ));
    assert_eq!(home.census().unwrap().in_flight_effects, 0);
    assert_eq!(
        home.next_due().unwrap(),
        Some(Timestamp::from_unix_micros(0))
    );
    let due = home.work_due(MAIN, true).unwrap();
    assert!(due.effects.is_some_and(|effects| effects <= due.now));
    unchanged(&home);
    // The driver agrees: the claim is reconciled, which activates.
    let probe = Adapter(
        |_: &Dispatch<'_>| -> DriverOutcome { panic!("an ambiguous send was resent") },
        |_: &worth_home::Probe<'_>| ReconcileOutcome::Confirmed,
    );
    assert_eq!(home.drive_effects(&probe, 1).unwrap().reconciled, 1);
    assert_eq!(home.effect(id).unwrap().state(), EffectState::Completed);
}
