//! An operator's resumption of an exhausted probe is audited beside the
//! home's elevations, never read as one.

use std::time::Duration;

use worth_query_host::{
    Acted, CursorKey, DriverOutcome, EffectDisposition, EffectDriver, EffectIntent, EffectRetry,
    Home, HomeConfig, RamDisk, RamMedia, ReconcileOutcome, Run,
};
use worth_query_host::{Dispatch, Probe};

use super::super::effects_and_schedules::{enroll, intent, ticket, Notify, Ops};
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
    let (home, _) = Home::<Ops>::builder(RamMedia::new(&RamDisk::new()), config)
        .open()
        .unwrap();
    let session = home.session(enroll(&home, "oncall")).unwrap();
    let row = ticket(&session);
    session
        .act::<Notify, _>(Run::Fresh, row.id(), None, |w| w.send_effect(intent(22)))
        .and_then(Acted::executed)
        .unwrap();
    let ledger = home.effects();
    let id = ledger.due_effects(1).unwrap()[0].id();
    for _ in 0..8 {
        if ledger.effect(id).unwrap().disposition() == EffectDisposition::ProbeExhausted {
            break;
        }
        ledger.drive_effects(&Lost, 1).unwrap();
        clock.advance(second * 2).unwrap();
    }
    let exhausted = ledger.effect(id).unwrap();
    assert_eq!(exhausted.disposition(), EffectDisposition::ProbeExhausted);
    ledger.resume_probe(id, exhausted.generation()).unwrap();

    assert_eq!(home.governance().break_glass_audits().unwrap(), []);
}
