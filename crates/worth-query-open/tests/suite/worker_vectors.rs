//! Executable conformance with the Lean model of one worker lane
//! (`proofs/lean/HostSoundness/GestureAndWorkIsolation.lean`): the waits
//! and ticks of its `workVector` are read from the Lean source and driven
//! through a home's own work graph, and the firings, the reports, the clock
//! and the retry each leaves are compared with the ones the model computes.

use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use worth_query_decl::EntityId;
use worth_query_host::{Acted, Error, Home, Run, Session, SnapshotRead, Tick};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_query_ops::{HomeTask, HomeTurn, HomeWork, Temporal};

use super::effects_and_schedules::{
    enroll, AllTickets, Edit, File, FileScheduleMode, Ops, OpsEditOp, OpsHooks, ScheduleActionKind,
    TemporalSpec,
};
use super::fixture::{clock, text, HOME};
use super::lean_vectors::{definition, numbers};

const WORK: &str =
    include_str!("../../../../proofs/lean/HostSoundness/GestureAndWorkIsolation.lean");

/// Event kind, three arguments and how far the observer moves the clock,
/// then the clock, the retry, whether the worker runs, each schedule's
/// firings and the length of the trace.
const ROW: usize = 12;

/// The fixture's clock when the model's reads zero.
const START: u64 = 1_000_000;

/// When the graph first wakes for maintenance, past every instant the
/// vector reaches.
const MAINTENANCE: u64 = START + 60_000_000;

/// What a schedule's next attempt does.
#[derive(Clone, Copy)]
enum Attempt {
    Fired,
    Refused,
    Panicked,
    Fatal,
}

/// The attempts `code` scripts, as base-6 digits with the first lowest, up
/// to the first that finds nothing owed.
fn attempts(mut code: u64) -> VecDeque<Attempt> {
    let mut script = VecDeque::new();
    loop {
        script.push_back(match code % 6 {
            1 => Attempt::Fired,
            3 => Attempt::Refused,
            4 => Attempt::Panicked,
            5 => Attempt::Fatal,
            _ => return script,
        });
        code /= 6;
    }
}

/// The three schedules in the order they fire in, with what is left of the
/// attempts each makes in the next tick.
#[derive(Default)]
struct Script {
    schedules: Vec<(EntityId, &'static [u8])>,
    attempts: [VecDeque<Attempt>; 3],
    definitions: u64,
}

impl Script {
    /// When schedule `at` is due: now, as a definition it never had before,
    /// or not within the vector when it owes nothing.
    fn due(&mut self, at: usize) -> Temporal {
        self.definitions += 1;
        let from = if self.attempts[at].is_empty() {
            MAINTENANCE
        } else {
            0
        };
        Temporal::AtOrAfter(Tick::new(from + self.definitions))
    }
}

/// A home whose schedules make the scripted attempts. One that fires and
/// owes another occurrence defines it in the commit that fires.
fn opened(time: &Arc<ManualClock>, script: &Arc<Mutex<Script>>) -> Home<Ops> {
    let config = HomeConfig::new(HOME, time.clone(), CursorKey::new([7; 32]));
    let script = script.clone();
    let hooks = OpsHooks {
        file_schedule: Arc::new(Mutex::new(FileScheduleMode::Scripted(Arc::new(
            move |occurrence| {
                let mut script = script.lock().unwrap();
                let is_mine = |(id, _): &(EntityId, _)| *id == occurrence.schedule();
                let at = script.schedules.iter().position(is_mine).unwrap();
                match script.attempts[at].pop_front().expect("an owed attempt") {
                    Attempt::Fired => {}
                    Attempt::Refused => {
                        return Err(worth_query_host::Error::observation_unavailable())
                    }
                    Attempt::Fatal => return Err(worth_store::Error::Crashed.into()),
                    Attempt::Panicked => {
                        drop(script);
                        panic!("the handler panics")
                    }
                }
                let (_, name) = script.schedules[at];
                let name = std::str::from_utf8(name).unwrap().to_string();
                let due = script.due(at);
                Ok(Some((format!("fired by {at}"), name, due)))
            },
        )))),
        ..OpsHooks::default()
    };
    let opened = worth_query_open::HomeBuilder::<Ops>::new(RamMedia::new(&RamDisk::new()), config)
        .provide(hooks)
        .bind_schedule::<File>()
        .open();
    opened.unwrap().0
}

struct Lane {
    home: Home<Ops>,
    time: Arc<ManualClock>,
    session: Session<Ops>,
    script: Arc<Mutex<Script>>,
    work: HomeWork<Ops>,
    /// The attempt the graph has issued and nothing has run yet.
    issued: Option<HomeTurn<'static>>,
    running: bool,
    /// How many retries were fixed, failures reported and fatal errors
    /// returned.
    marks: u64,
}

impl Lane {
    fn new() -> Self {
        let (time, script) = (clock(), Arc::new(Mutex::new(Script::default())));
        let home = opened(&time, &script);
        let session = home.session(enroll(&home, "author")).unwrap();
        let lane = Self {
            work: worth_query_ops::OpsHome::new(&home)
                .home_work(|| {})
                .unwrap(),
            home,
            time,
            session,
            script,
            issued: None,
            running: true,
            marks: 0,
        };
        let names: [&'static [u8]; 3] = [b"a", b"b", b"c"];
        let mut schedules = lane.define(|_| names);
        schedules.sort();
        lane.script.lock().unwrap().schedules = schedules;
        lane
    }

    /// Defines the named schedules anew, in order.
    fn define(
        &self,
        names: impl Fn(&Script) -> [&'static [u8]; 3],
    ) -> Vec<(EntityId, &'static [u8])> {
        let (ops, labels): (Vec<_>, Vec<_>) = {
            let mut script = self.script.lock().unwrap();
            let selected = names(&script);
            let mut ops = Vec::with_capacity(3);
            for (at, &name) in selected.iter().enumerate() {
                ops.push(OpsEditOp::DefineSchedule {
                    kind: ScheduleActionKind::File,
                    name: text(std::str::from_utf8(name).unwrap()),
                    temporal: TemporalSpec::from_temporal(script.due(at)),
                });
            }
            (ops, selected.to_vec())
        };
        let ids = self
            .session
            .act(Run::fresh(Edit {
                ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
            }))
            .and_then(Acted::executed)
            .unwrap()
            .0
            .schedules;
        ids.into_iter().zip(labels).collect()
    }

    fn now(&self) -> u64 {
        let now = self.home.clock().unwrap().unix_micros();
        u64::try_from(now).unwrap() - START
    }

    /// Plans: the schedule lane's attempt, if it is due and none is out.
    fn plan(&mut self) {
        if self.issued.is_none() {
            let report = |error: &Error| panic!("planning failed: {error}");
            let mut turns = self.work.advance(None, &report).unwrap();
            self.issued = turns.pop();
            assert!(turns.is_empty());
        }
    }

    /// One turn of the lane over schedules making these attempts, with an
    /// observer that moves the clock by `moved` at each report.
    fn turn(&mut self, codes: [u64; 3], moved: u64) {
        self.script.lock().unwrap().attempts = codes.map(attempts);
        self.define(|script| [0, 1, 2].map(|at| script.schedules[at].1));
        self.plan();
        let Some((job, run)) = self.issued.take() else {
            return;
        };
        assert_eq!(job.task(), HomeTask::Schedules);
        let result = run();
        let failed = result.is_err();
        let reports = Cell::new(0);
        let completed = self.work.complete(job, result, &|_| {
            reports.set(reports.get() + 1);
            self.time.advance(Duration::from_micros(moved)).unwrap();
        });
        self.marks += reports.get() + u64::from(failed);
        if let Err(error) = completed {
            assert!(error.is_fatal(), "{error}");
            self.running = false;
        }
    }

    /// The retry in force as the model codes it, zero for none. One that
    /// `expected` says has passed shows only by the attempt it lets out.
    fn retry(&mut self, expected: u64) -> u64 {
        if !self.running {
            return 0;
        }
        self.plan();
        let passed = (1..=self.now() + 1).contains(&expected);
        match (&self.issued, self.work.next_wake()) {
            (Some(_), _) => {
                assert!(passed, "an attempt came out with no retry passed");
                expected
            }
            (None, Some(wake)) if wake.get() < MAINTENANCE => wake.get() - START + 1,
            (None, _) => 0,
        }
    }

    /// How often each schedule has fired, by what it left in the home.
    fn fired(&self) -> [u64; 3] {
        let tickets = self.session.pin().unwrap().query(AllTickets).unwrap();
        [0, 1, 2].map(|at| {
            let title = text(&format!("fired by {at}"));
            let by = (tickets.rows().iter()).filter(|row| row.decode().unwrap().title == title);
            u64::try_from(by.count()).unwrap()
        })
    }

    fn observe(&mut self, expected: u64) -> Vec<u64> {
        let mut seen = vec![self.now(), self.retry(expected), u64::from(self.running)];
        seen.extend(self.fired());
        seen.push(self.marks);
        seen
    }
}

#[test]
fn every_tick_leaves_the_worker_the_lean_model_computes() {
    let vector = numbers(definition(WORK, "workVector"));
    assert!(!vector.is_empty() && vector.len().is_multiple_of(ROW));
    let mut lane = Lane::new();
    for (at, row) in vector.chunks(ROW).enumerate() {
        let [kind, a, b, c, moved, ref expected @ ..] = *row else {
            unreachable!("rows are twelve wide");
        };
        // A stopped worker takes no turn and waits for nothing.
        match kind {
            _ if !lane.running => {}
            0 => lane.time.advance(Duration::from_micros(a)).unwrap(),
            _ => lane.turn([a, b, c], moved),
        }
        assert_eq!(lane.observe(expected[1]), expected, "row {at}: {row:?}");
    }
}
