//! Custody of one provider key across duplicates, undo, redo, a preview and
//! a crash, observed at real provider calls. The fenced provider refuses a
//! closed send that arrives late. The unfenced one closes nothing, so its
//! late confirmation must stop the successor.
use super::super::{
    effect_ledger::intent,
    fixture::{clock, config, label, schema},
};
use super::{int, itf, same_as_committed, string};
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
    time::Duration,
};
use worth_home::{DeleteNote, Dispatch, EffectDriver, EffectPin, ForkNote, Home, Probe};
use worth_id::BranchId;
use worth_relational::{
    DriverOutcome, DurabilityPolicy, EffectDisposition, EffectIntent, EffectRecord, EffectRetry,
    EffectState, Inbound, ReconcileOutcome, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::ManualClock;

type Observation = Vec<(&'static str, String)>;

/// The provider's own book: sends still on their way, the generation it
/// closed and those it executed.
#[derive(Default)]
struct Book {
    queue: BTreeSet<u64>,
    closed: u64,
    ran: Vec<u64>,
}

/// One home and its provider, with the ledger rows the model calls 1 to 3.
struct Bench {
    disk: RamDisk,
    clock: Arc<ManualClock>,
    home: Option<Home>,
    rows: Mutex<Vec<u64>>,
    fenced: bool,
    book: Mutex<Book>,
    pins: Mutex<Vec<EffectPin>>,
    seen: Mutex<Vec<Observation>>,
}

struct Caller<'a, S, Q> {
    bench: &'a Bench,
    row: usize,
    send: S,
    ask: Q,
}

impl<S, Q> EffectDriver for Caller<'_, S, Q>
where
    S: Fn() -> DriverOutcome + Send + Sync,
    Q: Fn(u64) -> ReconcileOutcome + Send + Sync,
{
    fn dispatch(&self, send: &Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        assert_eq!(send.pin().effect(), self.bench.id(self.row));
        let generation = send.attempt().generation();
        assert!(self.bench.book.lock().unwrap().queue.insert(generation));
        self.bench.pins.lock().unwrap().push(send.pin());
        self.bench.observe("drive", self.row, 0, 0);
        (self.send)()
    }
    fn reconcile(&self, probe: &Probe<'_>) -> ReconcileOutcome {
        assert_eq!(probe.pin().effect(), self.bench.id(self.row));
        (self.ask)(probe.through_generation())
    }
}

fn no_send() -> DriverOutcome {
    panic!("unexpected send")
}
fn no_probe(_: u64) -> ReconcileOutcome {
    panic!("unexpected question")
}

fn open(disk: &RamDisk, clock: &Arc<ManualClock>) -> Home {
    let second = Duration::from_secs(1);
    let policy = EffectRetry::new(second, second, 3, 2, second, second).unwrap();
    let config = config(clock).effect_retry(policy);
    Home::open(RamMedia::new(disk), schema(), config).unwrap().0
}

impl Bench {
    fn new(fenced: bool) -> Self {
        let (disk, clock) = (RamDisk::new(), clock());
        let bench = Self {
            home: Some(open(&disk, &clock)),
            disk,
            clock,
            rows: Mutex::default(),
            fenced,
            book: Mutex::default(),
            pins: Mutex::default(),
            seen: Mutex::default(),
        };
        let op = if fenced { "open" } else { "open unfenced" };
        bench.observe(op, 0, 0, 0);
        bench
    }
    fn home(&self) -> &Home {
        self.home.as_ref().unwrap()
    }
    fn id(&self, row: usize) -> u64 {
        self.rows.lock().unwrap()[row - 1]
    }
    fn observe(&self, op: &str, row: usize, also: usize, generation: u64) {
        let rows: Vec<EffectRecord> = self
            .rows
            .lock()
            .unwrap()
            .iter()
            .map(|id| self.home().effect(*id).unwrap())
            .collect();
        let mut fields = vec![
            ("op", string(op)),
            ("row", int(row as i64)),
            ("also", int(also as i64)),
            ("gen", int(generation as i64)),
        ];
        let names = ["state1", "state2", "state3"];
        fields.extend(names.iter().enumerate().map(|(at, name)| {
            let state = rows.get(at).map_or("none", |row| match row.state() {
                EffectState::Pending => "pending",
                EffectState::InFlight { .. } => "flight",
                EffectState::Uncertain => "uncertain",
                EffectState::Completed => "done",
                EffectState::Cancelled => "cancelled",
                other => panic!("the script never reaches {other:?}"),
            });
            (*name, string(state))
        }));
        let names = ["note1", "note2", "note3"];
        fields.extend(names.iter().enumerate().map(|(at, name)| {
            let note = rows.get(at).map_or("", |row| match row.disposition() {
                _ if row.origin() != MAIN => "preview",
                _ if !row.dispatch_enabled() => "held",
                _ if row.waiting_on().is_some() => "waiting",
                EffectDisposition::SendsExhausted => "sends",
                EffectDisposition::ProbeExhausted => "probes",
                EffectDisposition::Contradictory => "disputed",
                EffectDisposition::Runnable | EffectDisposition::Waiting => "",
            });
            (*name, string(note))
        }));
        let names = ["gen1", "gen2", "gen3"];
        fields.extend(names.iter().enumerate().map(|(at, name)| {
            let generation = rows.get(at).map_or(0, EffectRecord::generation);
            (*name, int(generation as i64))
        }));
        let book = self.book.lock().unwrap();
        fields.push(("closed", int(book.closed as i64)));
        fields.push(("ran", int(book.ran.len() as i64)));
        self.seen.lock().unwrap().push(fields);
    }

    /// Enqueues the operation `copies` times on `branch`. Only a commit
    /// that also writes the domain can be undone.
    fn enqueue(&self, branch: BranchId, copies: usize, undoable: bool) -> usize {
        let receipt = self
            .home()
            .act(branch, |tx| {
                if undoable {
                    label(tx, "owner", 1);
                }
                for _ in 0..copies {
                    tx.enqueue_effect(intent(1));
                }
                Ok(())
            })
            .unwrap()
            .1;
        assert_eq!(receipt.effects().len(), copies);
        let mut rows = self.rows.lock().unwrap();
        rows.extend(receipt.effects());
        rows.len()
    }
    fn added(&self, copies: usize, undoable: bool) -> usize {
        let last = self.enqueue(MAIN, copies, undoable);
        let (row, also) = if copies == 2 {
            (last - 1, last)
        } else {
            (last, 0)
        };
        self.observe("enqueue", row, also, 0);
        last
    }

    /// Moves the clock to the next deadline the ledger holds, if any.
    fn wait(&self) {
        if let Some(due) = self.home().next_due().unwrap() {
            let ahead = due.unix_micros() - self.home().clock().unwrap().unix_micros();
            self.clock
                .advance(Duration::from_micros(ahead.max(0).unsigned_abs()))
                .unwrap();
        }
    }
    fn call(
        &self,
        row: usize,
        send: impl Fn() -> DriverOutcome + Send + Sync,
        ask: impl Fn(u64) -> ReconcileOutcome + Send + Sync,
    ) -> worth_home::DriveReport {
        let caller = Caller {
            bench: self,
            row,
            send,
            ask,
        };
        self.home().drive_effects(&caller, 1).unwrap()
    }
    /// A turn that must reach no provider.
    fn refused(&self, row: usize) {
        self.wait();
        self.refused_at_once(row);
    }
    fn refused_at_once(&self, row: usize) {
        assert_eq!(self.call(row, no_send, no_probe), Default::default());
        self.observe("drive", row, 0, 0);
    }
    fn sent(&self, row: usize, reply: impl Fn() -> DriverOutcome + Send + Sync) {
        self.wait();
        assert_eq!(self.call(row, &reply, no_probe).dispatched, 1);
    }
    fn lost(&self, row: usize) {
        self.sent(row, || DriverOutcome::Uncertain);
        self.observe("unknown", row, 0, 0);
    }
    fn completed(&self, row: usize, generation: u64) {
        self.sent(row, || {
            self.deliver(generation);
            DriverOutcome::Completed
        });
        self.observe("completed", row, 0, 0);
    }
    fn asked(&self, row: usize, op: &str) {
        self.wait();
        let report = self.call(row, no_send, |generation| match op {
            "closed" => {
                if self.fenced {
                    let mut book = self.book.lock().unwrap();
                    book.closed = book.closed.max(generation);
                }
                ReconcileOutcome::ProvenNotExecuted
            }
            "confirmed" => ReconcileOutcome::Confirmed,
            _ => ReconcileOutcome::StillUncertain,
        });
        assert_eq!(report.reconciled, 1);
        let generation = self.home().effect(self.id(row)).unwrap().generation();
        self.observe(op, row, 0, if op == "confirmed" { generation } else { 0 });
    }
    fn deliver(&self, generation: u64) {
        {
            let mut book = self.book.lock().unwrap();
            assert!(book.queue.remove(&generation));
            if generation > book.closed {
                book.ran.push(generation);
            }
        }
        self.observe("deliver", 0, 0, generation);
    }
    /// The process dies with its send on the way.
    fn crash(&mut self, row: usize) {
        self.wait();
        let dies = || {
            self.disk.crash();
            panic!("power loss before the reply is recorded")
        };
        let call = std::panic::AssertUnwindSafe(|| self.call(row, dies, no_probe));
        assert!(std::panic::catch_unwind(call).is_err());
        self.home = None;
        self.home = Some(open(&self.disk, &self.clock));
        self.observe("crash", 0, 0, 0);
    }
    fn undo(&self, row: usize, also: usize) {
        self.home().undo(MAIN, None).unwrap();
        self.observe("undo", row, also, 0);
    }
    fn redo(&self, row: usize) {
        self.home().redo(MAIN, None).unwrap();
        self.observe("redo", row, 0, 0);
    }
    fn into_seen(self) -> Vec<Observation> {
        self.seen.into_inner().unwrap()
    }
}

/// A crash leaves the owner's send in the provider's queue. Its closure and
/// withdrawal hand the key to the waiter, and the old send arrives late.
fn crashed_owner() -> Vec<Observation> {
    let mut bench = Bench::new(true);
    let owner = bench.added(1, true);
    bench.crash(owner);
    let waiter = bench.added(1, false);
    bench.asked(owner, "held");
    bench.refused(waiter);
    bench.asked(owner, "closed");
    bench.undo(owner, 0);
    bench.deliver(1);
    bench.completed(waiter, 2);
    bench.redo(owner);
    bench.refused(owner);
    bench.into_seen()
}

/// One undo withdraws the owner and a waiter together. The other waiter
/// inherits the key.
fn withdrawn_pair() -> Vec<Observation> {
    let bench = Bench::new(true);
    let second = bench.added(2, true);
    bench.lost(1);
    bench.refused(second);
    let third = bench.added(1, false);
    bench.refused(third);
    bench.asked(1, "closed");
    bench.undo(1, second);
    bench.completed(third, 2);
    bench.into_seen()
}

/// Two unanswered questions park the row. An owner resumes it, and only a
/// closed generation is ever sent again. A preview never sends at all.
fn resumed_question() -> Vec<Observation> {
    let bench = Bench::new(true);
    let owner = bench.added(1, true);
    let branch = bench
        .home()
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let preview = bench.enqueue(branch, 1, false);
    bench.observe("preview", preview, 0, 0);
    bench.lost(owner);
    bench.refused_at_once(preview);
    bench
        .home()
        .delete_branch(branch, None, DeleteNote::None)
        .unwrap();
    bench.observe("delete", 0, 0, 0);
    bench.asked(owner, "held");
    bench.asked(owner, "exhausted");
    bench.home().resume_probe(bench.id(owner), 1).unwrap();
    bench.observe("resume", owner, 0, 0);
    bench.asked(owner, "closed");
    bench.sent(owner, || {
        bench.deliver(2);
        DriverOutcome::Uncertain
    });
    bench.observe("unknown", owner, 0, 0);
    bench.asked(owner, "confirmed");
    bench.into_seen()
}

/// The provider never closed the first send. Its confirmation arrives while
/// the successor's own call is running, and that call's reply must not put
/// the disputed operation back to work.
fn false_closure() -> Vec<Observation> {
    let bench = Bench::new(false);
    let owner = bench.added(1, true);
    let waiter = bench.added(1, false);
    bench.lost(owner);
    bench.refused(waiter);
    bench.deliver(1);
    bench.asked(owner, "closed");
    bench.undo(owner, 0);
    bench.sent(waiter, || {
        let late = bench.pins.lock().unwrap()[0];
        assert!(matches!(
            bench.home().report(late, ReconcileOutcome::Confirmed),
            Ok(Inbound::ConflictingReport { .. })
        ));
        bench.observe("confirmed", owner, 0, 1);
        DriverOutcome::Uncertain
    });
    bench.observe("unknown", waiter, 0, 0);
    assert_eq!(bench.home().next_due().unwrap(), None);
    bench.refused(waiter);
    let third = bench.added(1, false);
    bench.refused(third);
    bench.into_seen()
}

#[test]
fn one_key_keeps_one_owner_through_crash_undo_preview_and_false_closure() {
    let seen = [
        crashed_owner(),
        withdrawn_pair(),
        resumed_question(),
        false_closure(),
    ]
    .concat();
    same_as_committed(
        "conformance/effect_ownership.itf.json",
        include_str!("../../../../../proofs/quint/conformance/effect_ownership.itf.json"),
        &itf(&seen),
    );
}
