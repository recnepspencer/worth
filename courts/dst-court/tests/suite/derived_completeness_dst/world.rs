//! One home on a disk that may fail, and the check every step ends in.

use std::cell::Cell;
use std::num::NonZeroUsize;
use std::sync::Arc;

use dst_court::{Rng, Trace};
use worth_exec::ExecutionRequestPolicy;
use worth_home::{CommitOutcome, Home, HomeConfig};
use worth_id::{BranchId, CommitId};
use worth_relational::{Error, MAIN};
use worth_store::{FaultPlan, RamDisk, RamMedia};
use worth_value::{ManualClock, Timestamp, Value};

use super::boxes::{cover, ANYWHERE, MET, MET_EARLIER};
use super::declared::{schema, CHAIN, NEAREST};
use super::edits::{write_all, Edit, Slots};
use super::scratch::{admit_reader, held, Inputs};
use super::HOME;
use crate::suite::coverage::Coverage;
use crate::suite::power_loss::{crash_within, crashed};

pub(super) struct World {
    seed: u64,
    pub(super) rng: Rng,
    pub(super) coverage: Coverage,
    pub(super) slots: Slots,
    /// Every commit some branch stood at, merges apart with their branch.
    pub(super) commits: Vec<CommitId>,
    pub(super) merges: Vec<(BranchId, CommitId)>,
    /// History lines an undo kept.
    pub(super) lines: Vec<BranchId>,
    /// The commit a home starts at, which changed nothing.
    root: CommitId,
    clock: Arc<ManualClock>,
    disk: RamDisk,
    home: Option<Home>,
}

/// Odd seeds settle ranked waves from the proposals of four workers.
fn open(
    disk: &RamDisk,
    clock: &Arc<ManualClock>,
    (plan, seed): (FaultPlan, u64),
) -> Result<Home, Error> {
    let workers = if seed % 2 == 1 {
        ExecutionRequestPolicy::Automatic(NonZeroUsize::new(4).expect("four"))
    } else {
        ExecutionRequestPolicy::Serial
    };
    let config = HomeConfig::new(HOME, clock.clone())
        .birth_key(crate::suite::birth_key())
        .workers(workers);
    Home::open(RamMedia::with_faults(disk, plan), schema(), config).map(|(home, _)| home)
}

impl World {
    pub(super) fn new(seed: u64) -> Self {
        let mut rng = Rng::new(seed);
        let disk = RamDisk::new();
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
        let home = open(&disk, &clock, (FaultPlan::none(), seed)).expect("a fresh disk opens");
        let root = home.branch(MAIN).expect("main is there").head();
        let mut slots = Slots::default();
        home.act(MAIN, |tx| {
            admit_reader(tx)?;
            let sheets = [(); 2].map(|()| Edit::sheet(&mut rng, &mut slots));
            write_all(tx, &sheets)
        })
        .expect("the home takes its sheets");
        Self {
            seed,
            rng,
            coverage: Coverage::default(),
            slots,
            commits: Vec::new(),
            merges: Vec::new(),
            lines: Vec::new(),
            root,
            clock,
            disk,
            home: Some(home),
        }
    }

    fn home(&self) -> &Home {
        self.home.as_ref().expect("the home is open")
    }

    /// A process that exits, and often a new one whose disk will fail.
    pub(super) fn reopen(&mut self) {
        self.home = None;
        loop {
            let plan = if self.rng.chance(1, 2) {
                crash_within(&mut self.rng, 400)
            } else {
                FaultPlan::none()
            };
            match open(&self.disk, &self.clock, (plan, self.seed)) {
                Ok(home) => break self.home = Some(home),
                Err(error) if crashed(&error) => self.disk.crash(),
                Err(error) => panic!("the home did not reopen: {error:?}"),
            }
        }
        // Outputs are rebuilt, or taken from a checkpoint, on every branch.
        for branch in self.branches() {
            self.check(branch);
        }
    }

    /// Runs `act`. A disk that failed under it is replaced by what
    /// survived, and the call has no result.
    pub(super) fn run<T>(
        &mut self,
        act: impl FnOnce(&Home) -> Result<T, Error>,
    ) -> Option<Result<T, Error>> {
        match act(self.home()) {
            Err(error) if crashed(&error) => {
                self.coverage.note("crash under a step");
                self.disk.crash();
                self.reopen();
                None
            }
            result => Some(result),
        }
    }

    pub(super) fn must<T>(&mut self, act: impl FnOnce(&Home) -> Result<T, Error>) -> Option<T> {
        self.run(act)
            .map(|result| result.unwrap_or_else(|error| panic!("the home refused: {error:?}")))
    }

    /// Every durable branch, history lines included.
    pub(super) fn branches(&self) -> Vec<BranchId> {
        let branches = self.home().branches().expect("an open home lists branches");
        (branches.iter())
            .filter(|reference| reference.gesture_of.is_none())
            .map(|reference| reference.id())
            .collect()
    }

    /// A branch that takes commits.
    pub(super) fn branch(&mut self) -> BranchId {
        let mut branches = self.branches();
        branches.retain(|branch| !self.lines.contains(branch));
        *self.rng.pick(&branches).expect("main is always there")
    }

    /// The inputs `branch` holds now.
    pub(super) fn inputs(&mut self, branch: BranchId) -> Option<Inputs> {
        self.must(|home| held(home, branch))
            .map(|(inputs, _)| inputs)
    }

    pub(super) fn draw(&mut self, inputs: &Inputs) -> Vec<Edit> {
        let count = self.rng.range(1, 3);
        (0..count)
            .map(|_| Edit::random(&mut self.rng, &mut self.slots, inputs))
            .collect()
    }

    /// The branch's outputs are those its inputs alone derive.
    pub(super) fn check(&mut self, branch: BranchId) {
        let read = self.run(|home| Ok((home.branch(branch)?.head(), held(home, branch)?)));
        let (head, (inputs, outputs)) = match read {
            // A crash reopened the home, which checked every branch.
            None | Some(Err(Error::UnknownBranch(_))) => return,
            Some(read) => read.expect("a branch reads"),
        };
        if head != self.root && !self.commits.contains(&head) {
            self.commits.push(head);
        }
        if !outputs.emitted.is_empty() {
            self.coverage.note("emitted rows");
        }
        for (aspect, shape) in [
            (CHAIN, "an output reached through another"),
            (NEAREST, "a probe of earlier ranks"),
        ] {
            if outputs.cells.keys().any(|(_, found)| *found == aspect) {
                self.coverage.note(shape);
            }
        }
        for (aspect, shape) in [
            (MET, "a box met another"),
            (MET_EARLIER, "a box met an earlier one"),
        ] {
            let least = u64::from(aspect == MET);
            let met =
                |fields: &Vec<Value>| matches!(&fields[..], [Value::UInt(n), _] if *n > least);
            let mut cells = outputs.cells.iter();
            if cells.any(|((_, found), fields)| *found == aspect && met(fields)) {
                self.coverage.note(shape);
            }
        }
        if let Some(parting) = outputs.parting(&inputs.recomputed()) {
            panic!("{branch:?} at {head} holds what its inputs do not derive: {parting}");
        }
    }

    pub(super) fn step(&mut self, step: usize, trace: &mut Trace) {
        let branch = self.branch();
        match self
            .rng
            .weighted(&[24, 8, 5, 9, 5, 5, 5, 4, 3, 7, 5, 2, 3, 2, 2])
        {
            0 => self.commit(branch, step, trace),
            1 => self.race(branch, step, trace),
            2 => self.fork(branch, step, trace),
            3 => self.merge_any(branch, step, trace),
            4 => self.criss_cross(branch, step, trace),
            5 => self.replay(branch, false, step, trace),
            6 => self.replay(branch, true, step, trace),
            7 => self.reapply(step, trace),
            8 => self.gesture(branch, step, trace),
            9 => self.undo(branch, step, trace),
            10 => self.redo(branch, step, trace),
            11 => self.delete(step, trace),
            12 => {
                trace.op(step, "checkpoint");
                self.coverage.note("checkpoint");
                self.must(|home| home.checkpoint().map(drop));
            }
            13 => {
                trace.op(step, "restart");
                self.coverage.note("restart");
                self.reopen();
            }
            _ => {
                trace.op(step, "power loss");
                self.coverage.note("power loss");
                self.disk.crash();
                self.reopen();
            }
        }
        self.check(branch);
    }

    /// One commit of one to three edits.
    pub(super) fn commit(&mut self, branch: BranchId, step: usize, trace: &mut Trace) {
        let Some(inputs) = self.inputs(branch) else {
            return;
        };
        let edits = self.draw(&inputs);
        trace.op(step, format_args!("commit on {branch:?}: {edits:?}"));
        let moved = |edit: &Edit| matches!(edit, Edit::Move(sheet, scope) if inputs.rows[sheet].0 != *scope);
        let moves = edits.iter().any(moved);
        if self
            .must(|home| home.act(branch, |tx| write_all(tx, &edits)).map(drop))
            .is_some()
        {
            self.coverage
                .note(if moves { "scope moved" } else { "commit" });
            let rehomed = |edit: &Edit| match edit {
                Edit::Rehome { cell, sheet, .. } => inputs.sheet_of(*cell) != Some(*sheet),
                _ => false,
            };
            if edits.iter().any(rehomed) {
                self.coverage.note("a cell changed owner");
            }
        }
    }

    /// A transaction that commits after another moved its branch.
    fn race(&mut self, branch: BranchId, step: usize, trace: &mut Trace) {
        let Some(inputs) = self.inputs(branch) else {
            return;
        };
        let (mine, mut theirs) = (self.draw(&inputs), self.draw(&inputs));
        let mut reader_added = false;
        if self.rng.chance(1, 2)
            && let Some(reader) = Edit::new_reader(&mut self.rng, &inputs, &mine)
        {
            theirs = vec![reader];
            reader_added = true;
        }
        trace.op(
            step,
            format_args!("{mine:?} on {branch:?} races {theirs:?}"),
        );
        let area = self.rng.chance(1, 2).then(|| cover(&mut self.rng));
        let probed = Cell::new(None);
        let raced = self.run(|home| {
            let mut tx = home.begin(branch, None)?;
            let asked = area.map(|area| tx.spatial(ANYWHERE, &area)).transpose()?;
            write_all(&mut tx, &mine)?;
            home.act(branch, |tx| write_all(tx, &theirs))?;
            let between = home.branch(branch)?.head();
            let now = home.begin(branch, None)?;
            let now = area.map(|area| now.spatial(ANYWHERE, &area)).transpose()?;
            probed.set(area.is_some().then(|| asked == now));
            match home.commit(tx) {
                CommitOutcome::Committed(_) => Ok(home.branch(branch)?.head() != between),
                CommitOutcome::ProvenNoEffect(error) | CommitOutcome::Indeterminate(error) => {
                    Err(error)
                }
            }
        });
        match (&raced, probed.get()) {
            (Some(Ok(_)), Some(false)) => panic!("a commit outlived the boxes it had probed"),
            (Some(Ok(true)), Some(true)) => {
                self.coverage.note("a probe of the whole index stood");
            }
            (Some(Err(_)), Some(false)) => {
                self.coverage.note("a probe of the whole index refused");
            }
            _ => {}
        }
        match raced {
            Some(Ok(true)) => self.coverage.note("rebased commit"),
            Some(Err(Error::Conflict(reason))) => {
                trace.note(format_args!("refused: {reason:?}"));
                self.coverage.note(if reader_added {
                    "race with a new reader refused"
                } else {
                    "racing commit refused"
                });
            }
            None | Some(Ok(false)) => {}
            Some(Err(error)) => panic!("a racing commit: {error:?}"),
        }
    }
}
