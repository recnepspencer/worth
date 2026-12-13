//! One home on a crashing disk, its previews, and the provider its
//! effects go to.

use std::sync::Arc;
use std::time::Duration;

use dst_court::{Rng, Trace};
use worth_authz::FieldPolicy;
use worth_home::{DeleteNote, EffectPin, ForkNote, Home, HomeConfig, MergeOptions};
use worth_id::{BranchId, HomeId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{
    AspectDecl, DurabilityPolicy, EffectDisposition, EffectIntent, EffectPayload, EffectRecord,
    EffectRetry, EffectState, Error, IdempotencyKey, Inbound, ReconcileOutcome, Schema, Tx, MAIN,
};
use worth_store::{Error as StoreError, FaultEffect, FaultPlan, RamDisk, RamMedia};
use worth_value::{InlineBytes, ManualClock, Timestamp, Value};

use super::oracle::Ledger;
use super::provider::{Network, Script};
use super::Tally;

const ITEM: TableId = TableId::new(1);
const COUNT: SchemaAspectId = SchemaAspectId::new(1);
const SCOPE: ScopeKey = ScopeKey::new(1);
const HOME: HomeId = HomeId::from_bytes([0xEC; 16]);
/// Resuming a question records an audit effect of its own; only effects
/// to this destination reach the provider.
pub(super) const PROVIDER: u64 = 3;
const SENDS: u32 = 3;
const PREVIEWS: usize = 3;

pub(super) struct World {
    pub(super) rng: Rng,
    pub(super) tally: Tally,
    pub(super) network: Arc<Network>,
    pub(super) ledger: Ledger,
    lies: bool,
    disk: RamDisk,
    clock: Arc<ManualClock>,
    home: Option<Home>,
    previews: Vec<BranchId>,
    newest: u64,
}

fn intent(operation: u64) -> EffectIntent {
    EffectIntent {
        destination: PROVIDER,
        operation,
        payload: EffectPayload::Inline(InlineBytes::from_array(&[7])),
    }
}

/// Whether the disk failed under the call.
fn crashed(error: &Error) -> bool {
    match error {
        Error::OutcomeUnknown(cause) => crashed(cause),
        Error::Store(StoreError::Crashed) | Error::Poisoned => true,
        _ => false,
    }
}

impl World {
    pub(super) fn new(seed: u64, lies: bool) -> Self {
        let disk = RamDisk::new();
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
        let mut world = Self {
            rng: Rng::new(seed),
            tally: Tally::default(),
            network: Arc::new(Network::new(&disk, &clock)),
            ledger: Ledger::default(),
            lies,
            disk,
            clock,
            home: None,
            previews: Vec::new(),
            newest: 1,
        };
        world.open(false);
        world
    }

    fn home(&self) -> &Home {
        self.home.as_ref().expect("the home is open")
    }

    /// Opens the home on whatever the disk kept.
    pub(super) fn open(&mut self, faults: bool) {
        self.home = None;
        let second = Duration::from_secs(1);
        let retry = EffectRetry::new(second, 2 * second, SENDS, 3, second, second)
            .expect("the retry bounds are ordered");
        loop {
            let plan = if faults && self.rng.chance(1, 2) {
                let effect = *self
                    .rng
                    .pick(&[
                        FaultEffect::CrashBefore,
                        FaultEffect::CrashAfter,
                        FaultEffect::TornWrite { keep: 9 },
                    ])
                    .expect("the pool is not empty");
                FaultPlan::crash_at_step(1 + self.rng.below(200), effect)
            } else {
                FaultPlan::none()
            };
            let schema = Schema::builder()
                .table(ITEM)
                .aspect(AspectDecl::fields(COUNT, ITEM, &[FieldPolicy::Open]))
                .build()
                .expect("the schema is valid");
            match Home::open(
                RamMedia::with_faults(&self.disk, plan),
                schema,
                HomeConfig::new(HOME, self.clock.clone()).effect_retry(retry),
            ) {
                Ok((home, _)) => {
                    let live = home.branches().expect("lists the branches");
                    self.previews.retain(|preview| {
                        live.iter().any(|branch| branch.id == *preview && branch.is_live())
                    });
                    self.home = Some(home);
                    return;
                }
                Err(error) => assert!(crashed(&error), "the home did not reopen: {error:?}"),
            }
        }
    }

    /// Runs `act` on the home. A disk that failed under it is replaced by
    /// what survived, and the call has no result.
    fn run<T>(&mut self, act: impl FnOnce(&Home) -> Result<T, Error>) -> Option<Result<T, Error>> {
        match act(self.home()) {
            Err(error) if crashed(&error) => {
                self.tally.note("crash under a step");
                self.open(true);
                None
            }
            result => Some(result),
        }
    }

    fn must<T>(&mut self, act: impl FnOnce(&Home) -> Result<T, Error>) -> Option<T> {
        self.run(act)
            .map(|result| result.expect("the home accepts the call"))
    }

    /// Reads the home, again from what survived if the disk fails under it.
    fn read<T>(&mut self, read: impl Fn(&Home) -> Result<T, Error>) -> T {
        loop {
            if let Some(found) = self.must(&read) {
                return found;
            }
        }
    }

    /// Every effect addressed to the provider.
    pub(super) fn rows(&mut self) -> Vec<EffectRecord> {
        let mut rows = self.read(Home::effects);
        rows.retain(|row| row.intent().destination == PROVIDER);
        rows
    }

    pub(super) fn key(&self, row: &EffectRecord) -> IdempotencyKey {
        row.intent().key(HOME)
    }

    /// A recent operation, so that owners, duplicates and previews meet.
    fn operation(&mut self) -> u64 {
        self.newest += u64::from(self.rng.chance(1, 4));
        self.newest - self.rng.below(self.newest.min(3))
    }

    pub(super) fn step(&mut self, step: usize, trace: &mut Trace) {
        match self.rng.weighted(&[4, 5, 3, 1, 1, 5, 3, 9, 8, 3, 3, 2, 1, 1, 1]) {
            0 => self.enqueue(MAIN, true, step, trace),
            1 => self.enqueue(MAIN, false, step, trace),
            2 => self.enqueue_on_preview(step, trace),
            3 => self.merge_preview(step, trace),
            4 => self.delete_preview(step, trace),
            5 => self.undo(step, trace),
            6 => self.redo(step, trace),
            7 => self.wait(step, trace),
            8 => self.drive(step, trace),
            9 => {
                trace.op(step, "queued sends arrive");
                let mut rng = self.rng.split();
                self.network.deliver(&mut rng, (1, 2));
            }
            10 => self.report(step, trace),
            11 => self.resume(step, trace),
            12 => {
                trace.op(step, "checkpoint");
                self.must(|home| home.checkpoint());
            }
            13 => {
                trace.op(step, "restart");
                self.open(true);
            }
            _ => {
                trace.op(step, "power loss");
                self.disk.crash();
                self.open(true);
            }
        }
    }

    fn enqueue(&mut self, branch: BranchId, commits: bool, step: usize, trace: &mut Trace) {
        let operation = self.operation();
        trace.op(
            step,
            format_args!("enqueue {operation} on {branch:?}, with a commit: {commits}"),
        );
        self.must(|home| {
            home.act(branch, |tx: &mut Tx| {
                if commits {
                    let item = tx.create(ITEM, 0, SCOPE)?;
                    tx.put(item, COUNT, vec![Value::Int(1)])?;
                }
                tx.enqueue_effect(intent(operation));
                Ok(())
            })
            .map(drop)
        });
    }

    fn enqueue_on_preview(&mut self, step: usize, trace: &mut Trace) {
        if self.previews.len() < PREVIEWS {
            let power_loss = DurabilityPolicy::PowerLossDurable;
            match self.must(|home| home.fork(MAIN, power_loss, ForkNote::None)) {
                Some(preview) => self.previews.push(preview),
                None => return,
            }
        }
        let preview = *self.rng.pick(&self.previews).expect("a preview is open");
        let commits = self.rng.chance(2, 3);
        self.enqueue(preview, commits, step, trace);
    }

    fn merge_preview(&mut self, step: usize, trace: &mut Trace) {
        let Some(preview) = self.rng.pick(&self.previews).copied() else {
            return;
        };
        trace.op(step, format_args!("merge {preview:?}"));
        let before = self.rows();
        let merged =
            self.must(|home| home.merge_branch(MAIN, preview, &MergeOptions::default(), None));
        if merged.is_some() {
            assert_eq!(self.rows(), before, "a merge moved an effect");
            self.tally.note("preview merged");
        }
    }

    fn delete_preview(&mut self, step: usize, trace: &mut Trace) {
        let Some(preview) = self.rng.pick(&self.previews).copied() else {
            return;
        };
        trace.op(step, format_args!("delete {preview:?}"));
        let mut expected = self.rows();
        if self
            .must(|home| home.delete_branch(preview, None, DeleteNote::None))
            .is_none()
        {
            return;
        }
        self.previews.retain(|open| *open != preview);
        let mut found = self.rows();
        let held = expected.iter().filter(|row| row.origin() == preview);
        if held.count() > 0 {
            self.tally.note("preview deleted with its effects");
        }
        assert!(
            found
                .iter()
                .all(|row| row.origin() != preview || row.state() == EffectState::Cancelled),
            "a deleted preview left an effect that could be sent"
        );
        expected.retain(|row| row.origin() != preview);
        found.retain(|row| row.origin() != preview);
        assert_eq!(found, expected, "deleting a preview moved another effect");
    }

    fn undo(&mut self, step: usize, trace: &mut Trace) {
        trace.op(step, "undo");
        let before = self.rows();
        match self.run(|home| home.undo(MAIN, None)) {
            None | Some(Err(Error::NothingToUndo)) => {}
            Some(Ok(_)) => {
                let withdrawn = self.rows().into_iter().zip(before).any(|(after, before)| {
                    after.generation() > 0
                        && after.state() == EffectState::Cancelled
                        && before.state() != EffectState::Cancelled
                });
                self.tally.note(if withdrawn {
                    "undo withdrew a closed send"
                } else {
                    "undo"
                });
            }
            Some(Err(Error::EffectAlreadySent { effect })) => {
                let row = self.read(|home| home.effect(effect));
                assert!(
                    row.state() != EffectState::Pending
                        || row.disposition() == EffectDisposition::Contradictory,
                    "undo refused over an unsent effect: {row:?}"
                );
                self.tally.note("undo refused over a sent effect");
            }
            Some(Err(error)) => panic!("undo: {error:?}"),
        }
    }

    fn redo(&mut self, step: usize, trace: &mut Trace) {
        trace.op(step, "redo");
        match self.run(|home| home.redo(MAIN, None)) {
            None | Some(Err(Error::NothingToRedo)) => {}
            Some(Ok(_)) => self.tally.note("redo"),
            Some(Err(error)) => panic!("redo: {error:?}"),
        }
    }

    fn wait(&mut self, step: usize, trace: &mut Trace) {
        trace.op(step, "wait for the next deadline");
        let due = self.read(Home::next_due);
        let now = self.read(Home::clock);
        let wait = due.map_or(1, |due| due.unix_micros() - now.unix_micros());
        self.clock
            .advance(Duration::from_micros(wait.max(0) as u64))
            .expect("the clock runs");
    }

    fn drive(&mut self, step: usize, trace: &mut Trace) {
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
    fn report(&mut self, step: usize, trace: &mut Trace) {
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
    pub(super) fn settle(&mut self, step: usize, trace: &mut Trace) {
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
