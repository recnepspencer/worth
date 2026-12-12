//! Pause a real provider call across the trace's claim and settle steps.
use super::super::super::effect_dispatch::DuringCall;
use super::{Answer, DriverOutcome, Duration, Script};

impl Script {
    pub(super) fn claim(&mut self, a: i64) -> Answer {
        // The driver selects due work, not a caller-specified id. Check
        // the requested row before a turn could select unrelated work.
        let id = self.effect(a);
        let ledger = self.home.effects();
        let row = ledger.effect(id).unwrap();
        if !row.is_dispatchable() {
            assert!(ledger.due_effects(8).unwrap().iter().all(|r| r.id() != id));
            assert!(matches!(
                ledger.effect_pin(id, &row.intent().key(super::HOME)),
                Err(worth_query_host::Error::Relational(e))
                    if matches!(*e, worth_relational::Error::EffectDispatchHeld { effect } if effect == id)
            ));
            return ("refused", self.state_of(a), 0);
        }
        let home = self.home.clone();
        let (entered, pin) = std::sync::mpsc::channel();
        let (finish, done) = std::sync::mpsc::channel();
        let done = std::sync::Mutex::new(done);
        let worker = std::thread::spawn(move || {
            home.effects()
                .drive_effects(
                    &DuringCall {
                        send: |s: &worth_query_host::Dispatch<'_>| {
                            entered.send(s.pin()).unwrap();
                            done.lock()
                                .unwrap()
                                .recv_timeout(Duration::from_secs(10))
                                .unwrap()
                        },
                        poll: |_: &worth_query_host::Probe<'_>| panic!("unexpected question"),
                    },
                    1,
                )
                .unwrap();
        });
        let pin = pin.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(pin.effect(), id);
        self.claims.insert(a, (pin, finish, worker));
        ("ok", self.state_of(a), 0)
    }

    pub(super) fn settle(&mut self, a: i64, b: i64) -> Answer {
        let (pin, finish, worker) = self.claims.remove(&a).unwrap();
        finish
            .send(if b == 0 {
                DriverOutcome::Completed
            } else {
                DriverOutcome::Uncertain
            })
            .unwrap();
        worker.join().unwrap();
        self.pins.insert(a, pin);
        ("ok", self.state_of(a), 0)
    }
}
