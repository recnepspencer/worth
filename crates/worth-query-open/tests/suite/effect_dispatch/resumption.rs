//! An operator's resumption of an exhausted probe is audited beside the
//! home's elevations, never read as one.

use std::time::Duration;

use worth_query_host::{Acted, Run};
use worth_query_open::{CursorKey, EffectRetry, HomeConfig, RamDisk, RamMedia};
use worth_query_ops::{Dispatch, Probe};
use worth_query_ops::{
    DriverOutcome, EffectDisposition, EffectDriver, EffectIntent, ReconcileOutcome,
};

use super::super::effects_and_schedules::{enroll, ticket, Ops, OpsHooks, OpsNotifyOp, SendEffect};
use super::super::fixture::{clock, HOME};

/// A provider that never says whether it sent anything.
struct Lost;

impl EffectDriver for Lost {
    fn dispatch(&self, _: &Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        DriverOutcome::Uncertain
    }

    fn reconcile(&self, _: &Probe<'_>) -> ReconcileOutcome {
        ReconcileOutcome::StillUncertain
    }
}

#[test]
fn resuming_the_first_effect_leaves_the_elevation_audits_readable() {
    let clock = clock();
    let second = Duration::from_secs(1);
    let retry = EffectRetry::new(second, second, 1, 1, second, second).unwrap();
    let config = HomeConfig::new(HOME, clock.clone(), CursorKey::new([7; 32]))
        .effect_retry(retry)
        .unwrap();
    let (home, _) =
        worth_query_open::HomeBuilder::<Ops>::new(RamMedia::new(&RamDisk::new()), config)
            .provide(OpsHooks::default())
            .open()
            .unwrap();
    let session = home.session(enroll(&home, "oncall")).unwrap();
    let _row = ticket(&session);
    session
        .act(Run::fresh(SendEffect::one(OpsNotifyOp::SendOpsEffect {
            operation: 22,
        })))
        .and_then(Acted::executed)
        .unwrap();
    let ledger = &home;
    let id = worth_query_ops::OpsHome::new(ledger)
        .due_effects(1)
        .unwrap()[0]
        .id();
    for _ in 0..8 {
        if worth_query_ops::OpsHome::new(ledger)
            .effect(id)
            .unwrap()
            .disposition()
            == EffectDisposition::ProbeExhausted
        {
            break;
        }
        worth_query_ops::OpsHome::new(ledger)
            .drive_effects(&Lost, 1)
            .unwrap();
        clock.advance(second * 2).unwrap();
    }
    let exhausted = worth_query_ops::OpsHome::new(ledger).effect(id).unwrap();
    assert_eq!(exhausted.disposition(), EffectDisposition::ProbeExhausted);
    worth_query_ops::OpsHome::new(ledger)
        .resume_probe(id, exhausted.generation())
        .unwrap();

    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .governance()
            .break_glass_audits()
            .unwrap(),
        []
    );
}
