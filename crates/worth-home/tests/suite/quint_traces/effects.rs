//! Observe the ledger inside actual release and renewal callbacks. The
//! simulated provider seals generation one, loses the first answer, then
//! receives a delayed old packet after the next release.
use super::super::{
    effect_ledger::enqueue,
    fixture::{clock, open, schema},
};
use super::{int, itf, same_as_committed, string};
use std::{sync::Mutex, time::Duration};
use worth_home::{Dispatch, EffectDriver, Home, Probe};
use worth_relational::{DriverOutcome, EffectIntent, EffectState, ReconcileOutcome};
use worth_store::RamDisk;
use worth_value::ManualClock;

type Observation = Vec<(&'static str, String)>;
#[derive(Default)]
struct Provider {
    closed: u64,
    delayed: Option<u64>,
    rejected: bool,
    observations: Vec<Observation>,
}
struct Puller<'a> {
    home: &'a Home,
    id: u64,
    clock: &'a ManualClock,
    provider: Mutex<Provider>,
}
impl Puller<'_> {
    fn observe(&self, op: &str) {
        let row = self.home.effect(self.id).unwrap();
        let phase = match row.state() {
            EffectState::Pending => "pending",
            EffectState::InFlight { .. } => "flight",
            EffectState::Uncertain => "held",
            EffectState::Accepted => "accepted",
            other => panic!("unexpected ledger state {other:?}"),
        };
        let mut p = self.provider.lock().unwrap();
        let fields = vec![
            ("op", string(op)),
            ("phase", string(phase)),
            ("gen", int(row.generation().try_into().unwrap())),
            ("closed", int(p.closed.try_into().unwrap())),
            ("rejected", p.rejected.to_string()),
        ];
        p.observations.push(fields);
    }
}
impl EffectDriver for Puller<'_> {
    fn dispatch(&self, s: &Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        self.observe("send");
        if s.attempt().generation() == 1 {
            self.provider.lock().unwrap().delayed = Some(s.attempt().generation());
            self.clock.advance(Duration::from_secs(1)).unwrap();
            s.renew().unwrap();
            self.observe("renew");
            DriverOutcome::Uncertain
        } else {
            {
                let mut p = self.provider.lock().unwrap();
                p.rejected = p.delayed.take().unwrap() <= p.closed;
            }
            self.observe("late");
            DriverOutcome::Accepted
        }
    }
    fn reconcile(&self, q: &Probe<'_>) -> ReconcileOutcome {
        let mut p = self.provider.lock().unwrap();
        let lost = p.closed == 0;
        p.closed = p.closed.max(q.through_generation());
        if lost {
            ReconcileOutcome::StillUncertain
        } else {
            ReconcileOutcome::ProvenNotExecuted
        }
    }
}
#[test]
fn effects_trace_checks_renewal_lost_closure_and_a_delayed_packet() {
    let clock = clock();
    let home = open(&RamDisk::new(), schema(), &clock);
    let puller = Puller {
        home: &home,
        id: enqueue(&home, 1),
        clock: &clock,
        provider: Mutex::default(),
    };
    puller.observe("open");
    for op in ["timeout", "lost", "seal", "accept"] {
        home.drive_effects(&puller, 1).unwrap();
        puller.observe(op);
        clock.advance(Duration::from_secs(1)).unwrap();
    }
    same_as_committed(
        "relational/effects.itf.json",
        include_str!("../../../../../proofs/quint/relational/effects.itf.json"),
        &itf(&puller.provider.into_inner().unwrap().observations),
    );
}
