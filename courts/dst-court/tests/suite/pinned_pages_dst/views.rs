//! Views held open on one home. An operator sees every field; an auditor
//! sees the rows with their sensitive text withheld. Both read, after every
//! step, exactly the rows they opened on, whatever happened since to the
//! branch, its history and the pages that held them.

mod edits;
mod held;

use std::collections::BTreeMap;
use std::sync::Arc;

use dst_court::{Rng, Trace};
use worth_authz::{Ability, FieldPolicy, Grant, GrantTarget, Rights};
use worth_home::{DeleteNote, ForkNote, Home, HomeConfig, Receipt};
use worth_id::{BranchId, CommitId, EntityId, HomeId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{AspectDecl, DurabilityPolicy, Error, IndexDecl, Schema, MAIN};
use worth_store::{Error as StoreError, RamDisk, RamMedia, SharedCachePool, StorageBudgetEnvelope};
use worth_value::{ManualClock, Timestamp, Value};

use super::{faults, Coverage};
use held::{Held, Rows, Version};

const NOTE: TableId = TableId::new(60);
const BODY: SchemaAspectId = SchemaAspectId::new(60);
const SECRET: SchemaAspectId = SchemaAspectId::new(61);
const SCOPE: ScopeKey = ScopeKey::__from_raw_storage(1);
const OPERATOR: EntityId = EntityId::new(TableId::new(90), 1, 0);
const AUDITOR: EntityId = EntityId::new(TableId::new(90), 2, 0);
const GRANT: TableId = TableId::new(92);

/// Rows a branch holds at most, branches open at once, and views held.
const ROWS: u64 = 16;
const BRANCHES: usize = 4;
const VIEWS: usize = 8;

/// One branch: its versions up to the head, and those undone since.
#[derive(Clone)]
struct Line {
    past: Vec<Version>,
    undone: Vec<Version>,
}

impl Line {
    fn new(head: CommitId, rows: Arc<Rows>) -> Self {
        Self {
            past: vec![(head, rows)],
            undone: Vec::new(),
        }
    }

    fn head(&self) -> &Version {
        self.past.last().expect("a branch has a head")
    }

    fn land(&mut self, receipt: &Receipt, rows: Arc<Rows>) {
        let commit = receipt.commit().expect("the write makes a commit");
        self.past.push((commit, rows));
        self.undone.clear();
    }

    fn holds(&self, commit: CommitId) -> bool {
        self.past
            .iter()
            .chain(&self.undone)
            .any(|(at, _)| *at == commit)
    }
}

/// What every branch shows. A fork the crash cut short has no known id.
type Heads = Vec<(Option<BranchId>, Arc<Rows>)>;

/// The media crashed under the step, which may have left these heads.
struct Crash(Option<Heads>);

fn is_crash(error: &Error) -> bool {
    match error {
        Error::OutcomeUnknown(cause) => is_crash(cause),
        Error::Store(StoreError::Crashed) | Error::Poisoned => true,
        _ => false,
    }
}

/// An operation that only a crash may stop.
fn must<T>(result: Result<T, Error>, after: Option<Heads>, what: &str) -> Result<T, Crash> {
    match result {
        Ok(value) => Ok(value),
        Err(error) if is_crash(&error) => Err(Crash(after)),
        Err(error) => panic!("{what}: unexpected refusal {error:?}"),
    }
}

/// One home, the views held on it and what its branches hold.
struct Desk {
    home: Option<Home>,
    views: Vec<Held>,
    lines: BTreeMap<BranchId, Line>,
    coverage: Coverage,
}

fn schema() -> Schema {
    Schema::builder()
        .table(NOTE)
        .aspect(AspectDecl::fields(BODY, NOTE, &[FieldPolicy::Open]))
        .aspect(AspectDecl::fields(SECRET, NOTE, &[FieldPolicy::Sensitive]))
        .index(IndexDecl::Ordered {
            aspect: BODY,
            field: 0,
        })
        .build()
        .expect("the schema is valid")
}

/// Drives one home for `steps` steps.
pub(super) fn simulate(rng: &mut Rng, steps: usize, trace: &mut Trace) -> Coverage {
    let disk = RamDisk::new();
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
    let envelope =
        StorageBudgetEnvelope::new(96 << 10, 0, 64 << 10, 4 << 20).expect("a valid envelope");
    let pool = SharedCachePool::new(envelope);
    let open = |media| {
        let config = HomeConfig::new(HomeId::from_bytes([0xD9; 16]), clock.clone())
            .birth_key(crate::suite::birth_key());
        Home::open(media, schema(), config.cache_pool(pool.clone())).map(|(home, _)| home)
    };
    let home = open(RamMedia::new(&disk)).expect("a new home opens");
    let mut desk = Desk::new(home);
    for step in 0..steps {
        let stepped = desk.act(rng, step, trace);
        let Err(Crash(after)) = stepped.and_then(|()| desk.check()) else {
            continue;
        };
        trace.note("the media crashed: every view closes, then a cold open");
        desk.coverage.note("home crash");
        loop {
            desk.views.clear();
            desk.home = None;
            disk.crash();
            match open(RamMedia::with_faults(&disk, faults(rng, 4_000))) {
                Ok(home) => desk.home = Some(home),
                Err(error) if is_crash(&error) => continue,
                Err(error) => panic!("a cold open refused: {error:?}"),
            }
            if desk.recover(after.as_ref()).is_ok() {
                break;
            }
        }
    }
    desk.coverage
}

impl Desk {
    fn new(home: Home) -> Self {
        let all = Rights::of(&[Ability::Read, Ability::ReadSensitive, Ability::Write]);
        home.act(MAIN, |tx| {
            for (slot, principal, rights) in [
                (1, OPERATOR, all),
                (2, AUDITOR, Rights::of(&[Ability::Read])),
            ] {
                tx.set_principal(principal, true)?;
                let id = EntityId::new(GRANT, slot, 0);
                let scope = GrantTarget::Scope(SCOPE);
                tx.grant(&Grant::allow(id, principal, rights, scope))?;
            }
            Ok(())
        })
        .expect("the setup commits");
        let head = home.branch(MAIN).expect("main exists").head();
        Self {
            home: Some(home),
            views: Vec::new(),
            lines: BTreeMap::from([(MAIN, Line::new(head, Arc::default()))]),
            coverage: Coverage::default(),
        }
    }

    fn home(&self) -> &Home {
        self.home.as_ref().expect("the home is open")
    }

    fn branch(&self, rng: &mut Rng) -> BranchId {
        *self
            .lines
            .keys()
            .nth(rng.index(self.lines.len()))
            .expect("in range")
    }

    /// Every head once `branch` (a new one if `None`) shows `rows`.
    fn after(&self, branch: Option<BranchId>, rows: &Arc<Rows>) -> Option<Heads> {
        let others = self.lines.iter().filter(|(id, _)| Some(**id) != branch);
        let heads = others.map(|(id, line)| (Some(*id), line.head().1.clone()));
        Some(heads.chain([(branch, rows.clone())]).collect())
    }

    /// Every held view reads its rows.
    fn check(&mut self) -> Result<(), Crash> {
        let before = self.home().tree_loads();
        for held in &self.views {
            held.check()?;
            if held.looks_back() {
                self.coverage.note("view of an earlier commit");
            }
            match self.lines.get(&held.branch) {
                None => self.coverage.note("view outlived its branch"),
                Some(line) if !line.holds(held.commit()) => {
                    self.coverage.note("view outlived its history")
                }
                Some(_) => {}
            }
        }
        if must(self.home().tree_loads(), None, "loads")? > must(before, None, "loads")? {
            self.coverage.note("view read from pages");
        }
        Ok(())
    }

    /// The reopened home shows every branch as before the step, or as the
    /// step would have left it.
    fn recover(&mut self, after: Option<&Heads>) -> Result<(), Crash> {
        let mut found = BTreeMap::new();
        for reference in must(self.home().branches(), None, "branches")? {
            let view = must(
                self.home().view(reference.id(), OPERATOR, None),
                None,
                "view",
            )?;
            let mut rows = Rows::new();
            for note in must(view.entities(NOTE, None), None, "rows")? {
                let text = |aspect| {
                    let row = must(view.get(note, aspect), None, "a row")?;
                    let row = row.expect("a listed note has its fields");
                    let value = row.fields()[0].value();
                    match value {
                        Some(Value::Text(text)) => Ok(text.clone()),
                        other => panic!("{note:?} {aspect:?} holds {other:?}"),
                    }
                };
                rows.insert(note, [text(BODY)?, text(SECRET)?]);
            }
            found.insert(reference.id(), Line::new(reference.head(), Arc::new(rows)));
        }
        let shows = |heads: &Heads| {
            heads.len() == found.len()
                && heads.iter().all(|(branch, rows)| match branch {
                    Some(branch) => found.get(branch).is_some_and(|line| line.head().1 == *rows),
                    None => (found.iter())
                        .any(|(id, line)| !self.lines.contains_key(id) && line.head().1 == *rows),
                })
        };
        let before = self.lines.iter();
        let before = before.map(|(id, line)| (Some(*id), line.head().1.clone()));
        assert!(
            shows(&before.collect()) || after.is_some_and(shows),
            "the recovered branches are neither the last acknowledged nor the interrupted ones"
        );
        self.lines = found;
        Ok(())
    }

    /// Opens a view of `branch`.
    fn hold(&mut self, rng: &mut Rng, branch: BranchId) -> Result<(), Crash> {
        let secrets = rng.chance(1, 2);
        let history = &self.lines[&branch].past;
        let held = Held::open(self.home(), (branch, history), secrets)?;
        self.views.push(held);
        Ok(())
    }

    fn act(&mut self, rng: &mut Rng, step: usize, trace: &mut Trace) -> Result<(), Crash> {
        let branch = self.branch(rng);
        match rng.weighted(&[34, 18, 16, 10, 8, 5, 4, 4, 4, 4, 2]) {
            1 => {
                if rng.chance(1, 2) {
                    trace.op(step, "reclaim home pages");
                    must(self.home().reclaim_pages(), None, "a reclaim").map(drop)
                } else {
                    trace.op(step, "checkpoint the home");
                    must(self.home().checkpoint(), None, "a checkpoint").map(drop)
                }
            }
            2 if self.views.len() < VIEWS => {
                trace.op(step, format_args!("hold a view of {branch:?}"));
                self.hold(rng, branch)
            }
            3 if !self.views.is_empty() => {
                let held = self.views.swap_remove(rng.index(self.views.len()));
                trace.op(step, format_args!("drop a view of {:?}", held.branch));
                self.coverage.note("view left");
                Ok(())
            }
            4 if self.lines[&branch].past.len() > 1 => {
                trace.op(step, format_args!("undo on {branch:?}"));
                let past = &self.lines[&branch].past;
                let after = self.after(Some(branch), &past[past.len() - 2].1);
                must(
                    self.home().undo(
                        &self
                            .home()
                            .branch_head(branch)
                            .expect("observe history head"),
                        None,
                    ),
                    after,
                    "an undo",
                )?;
                let line = self.lines.get_mut(&branch).expect("a live branch");
                line.undone.extend(line.past.pop());
                Ok(())
            }
            5 if !self.lines[&branch].undone.is_empty() => {
                trace.op(step, format_args!("redo on {branch:?}"));
                let next = self.lines[&branch].undone.last().expect("an undone commit");
                let after = self.after(Some(branch), &next.1);
                must(
                    self.home()
                        .branch_head(branch)
                        .and_then(|head| self.home().redo(&head, &head, None)),
                    after,
                    "a redo",
                )?;
                let line = self.lines.get_mut(&branch).expect("a live branch");
                line.past.extend(line.undone.pop());
                Ok(())
            }
            6 if self.lines.len() < BRANCHES => {
                trace.op(step, format_args!("fork {branch:?}"));
                let (head, rows) = self.lines[&branch].head().clone();
                let forked =
                    self.home()
                        .fork(branch, DurabilityPolicy::PowerLossDurable, ForkNote::None);
                let fork = must(forked, self.after(None, &rows), "a fork")?;
                self.lines.insert(fork, Line::new(head, rows));
                Ok(())
            }
            7 if branch != MAIN => {
                trace.op(step, format_args!("delete {branch:?}"));
                let others = self.lines.iter().filter(|(id, _)| **id != branch);
                let after = others.map(|(id, line)| (Some(*id), line.head().1.clone()));
                let after = Some(after.collect());
                let deleted = self.home().delete_branch(branch, None, DeleteNote::None);
                must(deleted, after, "a deletion")?;
                self.lines.remove(&branch);
                Ok(())
            }
            8 if self.views.len() < VIEWS => {
                trace.op(step, format_args!("a gesture over {branch:?}"));
                self.gesture(rng, branch)
            }
            9 => {
                trace.op(step, "views race edits and checkpoints");
                self.race(rng)
            }
            10 => {
                trace.op(step, "power loss");
                Err(Crash(None))
            }
            _ => {
                trace.op(step, format_args!("edit {branch:?}"));
                self.edit(rng, branch)
            }
        }
    }
}
