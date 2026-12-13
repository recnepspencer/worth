//! The home's turns at the provider, completions it volunteers, and the
//! quiet end in which everything still owed is finished.

use std::time::Duration;

use dst_court::Trace;
use worth_home::{EffectPin, Home};
use worth_relational::{EffectDisposition, EffectState, Inbound, ReconcileOutcome};

use super::super::provider::Script;
use super::World;

impl World {
    pub(super) fn wait(&mut self, step: usize, trace: &mut Trace) {
        trace.op(step, "wait for the next deadline");
        let due = self.read(Home::next_due);
        let now = self.read(Home::clock);
        let wait = due.map_or(1, |due| due.unix_micros() - now.unix_micros());
        self.clock
            .advance(Duration::from_micros(wait.max(0) as u64))
            .expect("the clock runs");
    }

    pub(super) fn drive(&mut self, step: usize, trace: &mut Trace) {
        for _ in 0..self.rng.range(1, 4) {
            let script = Script::draw(&mut self.rng, self.lies);
            trace.op(step, format_args!("drive, {script:?}"));
            self.network.follow(script);
            let network = self.network.clone();
            match self.must(|home| home.drive_effects(&*network, 1)) {
                Some(report) => trace.note(format_args!("{report:?}")),
                None => return,
            }
            self.check(trace);
        }
    }

    /// Whether the home recorded that this send can no longer execute.
    fn closed(&mut self, generation: u64, pin: &EffectPin) -> bool {
        let row = self.read(|home| home.effect(pin.effect()));
        row.generation() > generation
            || matches!(row.state(), EffectState::Pending | EffectState::Cancelled)
    }

    /// The provider volunteers a completion: a true one for a send it
    /// executed, or a false one for a send the home recorded as closed.
    pub(super) fn report(&mut self, step: usize, trace: &mut Trace) {
        let mut claims = Vec::new();
        for (key, operation) in self.network.operations() {
            for (generation, pin) in &operation.sent {
                let executed = operation.executed.contains(generation);
                if executed || self.closed(*generation, pin) && self.rng.chance(1, 8) {
                    claims.push((key, *generation, *pin, executed, operation.clone()));
                }
            }
        }
        let Some((key, generation, pin, executed, operation)) = self.rng.pick(&claims).cloned()
        else {
            return;
        };
        trace.op(
            step,
            format_args!(
                "report {} generation {generation}, executed: {executed}",
                key.operation
            ),
        );
        let reported = self.must(|home| home.report(pin, ReconcileOutcome::Confirmed));
        let Some(answer) = reported else { return };
        trace.note(format_args!("{answer:?}"));
        let disputed = matches!(answer, Inbound::ConflictingReport { .. });
        if executed && operation.barred.is_none() && !operation.lied {
            assert!(!disputed, "a true completion was disputed");
            self.tally.note("completion reported");
        }
        if !executed && operation.barred.is_none() {
            assert!(disputed, "a completion of a closed send was believed");
            self.tally.note("false completion disputed");
        }
        if executed && disputed && operation.lied {
            self.tally.note("lie exposed by a completion");
        }
        if disputed {
            // The dispute is durable before the report returns.
            self.network.bar(key, "its evidence is contradictory");
        }
    }

    /// An operator allows more questions about a parked operation.
    pub(super) fn resume(&mut self, step: usize, trace: &mut Trace) {
        let letters = self.read(|home| home.dead_letters(None, 64));
        for row in letters {
            if row.disposition() == EffectDisposition::ProbeExhausted {
                trace.op(step, format_args!("resume questions about {}", row.id()));
                self.tally.note("questions resumed");
                let resumed = self.must(|home| home.resume_probe(row.id(), row.generation()));
                if resumed.is_none() {
                    return;
                }
            }
        }
    }

    /// The network heals and every deadline passes.
    pub(in super::super) fn settle(&mut self, step: usize, trace: &mut Trace) {
        self.open(false);
        let mut rng = self.rng.split();
        self.network.deliver(&mut rng, (1, 1));
        self.network.follow(Script::RELIABLE);
        let network = self.network.clone();
        for _ in 0..64 {
            self.resume(step, trace);
            self.must(|home| home.drive_effects(&*network, 64));
            if self.read(Home::next_due).is_none() {
                return;
            }
            self.wait(step, trace);
        }
        panic!("the ledger never finished its work");
    }
}
