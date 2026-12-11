//! The crown jewel: a full `worth-relational` `Home` driven by seeded
//! random operations against an independent model. Cells, documents,
//! formulas and stages are created, written and deleted on forked
//! branches; derived outputs follow pointers `cell -> formula -> stage`,
//! and, no co-disclosure class joining them, read every target as one
//! never written, whatever it holds or wherever it sits (S8); commits race
//! and rebase; branches undo, redo, fast-forward, merge
//! (criss-cross included), revert, cherry-pick and adopt gestures; grants,
//! revocations, sharing and protections move the security plane; disclosed
//! reads, keyed runs, outbound effects and schedules run beside them; and
//! the media crashes at seeded operations under a tight cache envelope.
//!
//! After every step the touched branch is checked as each audience sees
//! it: every live derived value equals a cold recomputation, every indexed
//! query equals a full disclosed scan of the model, disclosed reads are
//! never stale or over-privileged, no branch movement rewinds a grant,
//! receipt, fired schedule or effect, and every cold open reproduces the
//! committed model exactly (or, for the step a crash cut short, exactly
//! the state before or after it).

mod branches;
mod checks;
mod edits;
mod effects;
mod history;
mod model;
mod plane;
mod race;
mod recovery;
mod schedule;

use std::sync::Arc;
use std::time::Duration;

use dst_court::{Matrix, Rng, Trace};
use worth_authz::{Ability, FieldPolicy, Grant, GrantTarget, Rights};
use worth_id::{BranchId, CommitId, EntityId, HomeId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{
    AspectDecl, CommitOutcome, DerivedDecl, DerivedOutput, Error, Home, HomeConfig, IndexDecl,
    Receipt, Schema, MAIN,
};
use worth_store::{Error as StoreError, RamDisk, SharedCachePool, StorageBudgetEnvelope};
use worth_value::{ManualClock, Timestamp, Value};

use super::matrix_run::run_matrix;
use model::Model;

pub const MATRIX: Matrix = Matrix::new("relational_home_dst", 24, 120);

const CELL: TableId = TableId::new(60);
const DOC: TableId = TableId::new(61);
const FORMULA: TableId = TableId::new(62);
const STAGE: TableId = TableId::new(63);
const ALARM: TableId = TableId::new(64);
/// A cell's ordered value.
const VALUE: SchemaAspectId = SchemaAspectId::new(60);
/// A cell's closed interval `[low, high]`.
const SPAN: SchemaAspectId = SchemaAspectId::new(61);
/// A cell's box `[min x, y, z, max x, y, z]`.
const BOX: SchemaAspectId = SchemaAspectId::new(62);
/// A cell's two multikey tags.
const TAGS: SchemaAspectId = SchemaAspectId::new(63);
/// A cell's sensitive note.
const NOTE: SchemaAspectId = SchemaAspectId::new(64);
/// A document's ranked text.
const TEXT: SchemaAspectId = SchemaAspectId::new(65);
/// A formula's pointer to a cell, and its derived result.
const TARGET: SchemaAspectId = SchemaAspectId::new(66);
const RESULT: SchemaAspectId = SchemaAspectId::new(67);
/// A stage's pointer to a formula, and its derived result.
const UPSTREAM: SchemaAspectId = SchemaAspectId::new(68);
const STAGED: SchemaAspectId = SchemaAspectId::new(69);
/// Set by a schedule's action when it fires.
const FIRED: SchemaAspectId = SchemaAspectId::new(70);

const PUBLIC: ScopeKey = ScopeKey::new(1);
const PRIVATE: ScopeKey = ScopeKey::new(2);
/// Reads, reads sensitive fields and writes both scopes.
const ADMIN: EntityId = EntityId::new(TableId::new(90), 1, 0);
/// Sees only what its grants on the public scope and on branches admit.
const GUEST: EntityId = EntityId::new(TableId::new(90), 2, 0);
const SCHEDULE: TableId = TableId::new(91);
const GRANT: TableId = TableId::new(92);
const ACTION: u64 = 7;
const HOME: HomeId = HomeId::from_bytes([0xD7; 16]);
/// Stands for a commit (or branch) the crashed step may have made.
const UNSEEN: CommitId = CommitId::from_bytes([0xEE; 32]);
const UNSEEN_BRANCH: BranchId = BranchId::new(u64::MAX);

#[test]
fn relational_home_dst() {
    run_matrix(&MATRIX, simulate);
}

/// The step was cut short by the media crashing under it. Besides the
/// model of everything acknowledged, the recovered home may hold any of
/// `afters`; `loose` effects may each be at either end, or claimed. A
/// `regrant` is an idempotent home write recovery re-issues, as a client
/// retries an ambiguous one, before taking the first after's grants.
struct Crash {
    afters: Vec<Model>,
    loose: bool,
    regrant: Option<plane::Regrant>,
}

impl Crash {
    fn lost() -> Self {
        Self {
            afters: Vec::new(),
            loose: false,
            regrant: None,
        }
    }

    fn after(after: &Model) -> Self {
        Self {
            afters: vec![after.clone()],
            loose: false,
            regrant: None,
        }
    }
}

/// Whether `error` is the media crashing (or the home it poisoned).
fn is_crash(error: &Error) -> bool {
    matches!(error, Error::Store(StoreError::Crashed) | Error::Poisoned)
}

/// Passes a refusal through, turns a crash into [`Crash`].
fn attempt<T>(result: Result<T, Error>) -> Result<Result<T, Error>, Crash> {
    match result {
        Err(error) if is_crash(&error) => Err(Crash::lost()),
        other => Ok(other),
    }
}

/// Passes a refusal through, turns a crash into [`Crash`] carrying `after`.
fn attempt_after<T>(result: Result<T, Error>, after: &Model) -> Result<Result<T, Error>, Crash> {
    attempt(result).map_err(|_| Crash::after(after))
}

/// An operation the model says must succeed.
fn must<T>(result: Result<T, Error>, what: &str) -> Result<T, Crash> {
    attempt(result)?.map_err(|error| panic!("{what}: unexpected refusal {error:?}"))
}

/// A commit outcome as a result, crashes (and indeterminate ones) apart.
fn landed(outcome: CommitOutcome, after: &Model) -> Result<Result<Receipt, Error>, Crash> {
    match outcome {
        CommitOutcome::Committed(receipt) => Ok(Ok(receipt)),
        CommitOutcome::ProvenNoEffect(error) if !is_crash(&error) => Ok(Err(error)),
        CommitOutcome::ProvenNoEffect(_) | CommitOutcome::Indeterminate(_) => {
            Err(Crash::after(after))
        }
    }
}

/// The commit a receipt names, if it made one.
fn commit_of(receipt: &Receipt) -> Option<CommitId> {
    receipt.commit()
}

fn int(value: i64) -> Vec<Value> {
    vec![Value::Int(value)]
}

fn int_in(fields: Option<Arc<[Value]>>) -> i64 {
    match fields.as_deref().and_then(<[Value]>::first) {
        Some(Value::Int(value)) => *value,
        _ => 0,
    }
}

fn schema() -> Schema {
    let open = FieldPolicy::Open;
    Schema::builder()
        .table(CELL)
        .table(DOC)
        .table(FORMULA)
        .table(STAGE)
        .table(ALARM)
        .aspect(AspectDecl::fields(VALUE, CELL, &[open]))
        .aspect(AspectDecl::fields(SPAN, CELL, &[open; 2]))
        .aspect(AspectDecl::fields(BOX, CELL, &[open; 6]))
        .aspect(AspectDecl::fields(TAGS, CELL, &[open; 2]))
        .aspect(AspectDecl::fields(NOTE, CELL, &[FieldPolicy::Sensitive]))
        .aspect(AspectDecl::fields(TEXT, DOC, &[open]))
        .aspect(AspectDecl::fields(TARGET, FORMULA, &[open]))
        .aspect(AspectDecl::fields(RESULT, FORMULA, &[open]))
        .aspect(AspectDecl::fields(UPSTREAM, STAGE, &[open]))
        .aspect(AspectDecl::fields(STAGED, STAGE, &[open]))
        .aspect(AspectDecl::fields(FIRED, ALARM, &[open]))
        .derived(DerivedDecl::tracked(RESULT, |reads, formula| {
            let result = match reads.follow(formula, TARGET, 0)? {
                Some(cell) => int_in(reads.get(cell, VALUE)?),
                None => 0,
            };
            Ok(DerivedOutput::Inline(int(result)))
        }))
        .derived(DerivedDecl::tracked(STAGED, |reads, stage| {
            let staged = match reads.follow(stage, UPSTREAM, 0)? {
                Some(formula) if reads.exists(formula)? => {
                    int_in(reads.get(formula, RESULT)?) * 100 + 1
                }
                _ => -1,
            };
            Ok(DerivedOutput::Inline(int(staged)))
        }))
        .index(IndexDecl::Ordered {
            aspect: VALUE,
            field: 0,
        })
        .index(IndexDecl::Interval {
            aspect: SPAN,
            low: 0,
            high: 1,
        })
        .index(IndexDecl::Spatial { aspect: BOX })
        .index(IndexDecl::Multikey { aspect: TAGS })
        .index(IndexDecl::Text {
            aspect: TEXT,
            field: 0,
        })
        .build()
        .expect("the simulator schema is valid")
}

/// Everything the simulation holds; `home` dies with each crash.
struct Sim {
    disk: RamDisk,
    clock: Arc<ManualClock>,
    pool: SharedCachePool,
    envelope: StorageBudgetEnvelope,
    process: Option<Home>,
    model: Model,
    rng: Rng,
    /// Entity slots are never reused, even across lost commits.
    next_slot: u64,
}

impl Sim {
    fn home(&self) -> &Home {
        self.process.as_ref().expect("a live home")
    }

    fn entity(&mut self, table: TableId) -> EntityId {
        self.next_slot += 1;
        EntityId::new(table, self.next_slot, 0)
    }

    /// A random live branch.
    fn branch(&mut self) -> BranchId {
        let branches: Vec<BranchId> = self.model.branches.keys().copied().collect();
        *self
            .rng
            .pick(&branches)
            .expect("a pick from a non-empty pool")
    }
}

fn config(clock: &Arc<ManualClock>, pool: &SharedCachePool) -> HomeConfig {
    HomeConfig::new(HOME, clock.clone()).cache_pool(pool.clone())
}

fn simulate(seed: u64, steps: usize, trace: &mut Trace) {
    let mut rng = Rng::new(seed);
    let disk = RamDisk::new();
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
    let envelope = StorageBudgetEnvelope::new((96 << 10) * rng.range(1, 2), 0, 64 << 10, 4 << 20)
        .expect("valid envelope");
    let pool = SharedCachePool::new(envelope);
    let home = recovery::open(&disk, &clock, &pool, &mut rng, trace, false);
    let genesis = home.branch(MAIN).expect("main exists").head();
    let model = Model::new(MAIN, genesis);
    let mut sim = Sim {
        disk,
        clock,
        pool,
        envelope,
        process: Some(home),
        model,
        rng,
        next_slot: 0,
    };
    setup(&mut sim);
    recovery::recover(&mut sim, Crash::lost(), trace);
    for step in 0..steps {
        let advance = Duration::from_micros(sim.rng.range(1, 4_000));
        sim.clock.advance(advance).expect("the clock advances");
        match act(&mut sim, step, trace)
            .and_then(|branch| checks::branch(&sim, branch).map(|()| branch))
        {
            Ok(branch) => {
                if let Some(reference) = sim.model.branches.get(&branch) {
                    trace.note(format_args!("  {branch:?} at {}", reference.head));
                }
                checks::envelope(&sim);
            }
            Err(crash) => {
                trace.note(format_args!("the media crashed under the step ({} candidates): power loss, then a cold open", crash.afters.len() + 1));
                recovery::recover(&mut sim, crash, trace);
            }
        }
    }
    trace.op(steps, "final power loss and clean cold open");
    recovery::reopen_final(&mut sim, trace);
}

/// The branch ids a run allocates stay below this; the admin may enter and
/// commit to each of them from the start.
const ADMIN_BRANCHES: u64 = 512;

/// Activates both principals and gives the admin every right it uses: the
/// data rights on both scopes, and entering and committing to every branch
/// the run can create, whatever ceiling a fork clamps its grants to.
fn setup(sim: &mut Sim) {
    let (_, receipt) = sim
        .home()
        .act(MAIN, |tx| {
            tx.set_principal(ADMIN, true)?;
            tx.set_principal(GUEST, true)?;
            for (slot, scope) in [(1, PUBLIC), (2, PRIVATE)] {
                let rights = Rights::of(&[Ability::Read, Ability::ReadSensitive, Ability::Write]);
                tx.grant(&Grant::allow(
                    EntityId::new(GRANT, slot, 0),
                    ADMIN,
                    rights,
                    GrantTarget::Scope(scope),
                ))?;
            }
            for branch in 0..ADMIN_BRANCHES {
                tx.grant(&Grant::allow(
                    EntityId::new(GRANT, 1 << 32 | branch, 0),
                    ADMIN,
                    Rights::of(&[Ability::Enter, Ability::Commit]),
                    GrantTarget::Branch(BranchId::new(branch)),
                ))?;
            }
            Ok(())
        })
        .expect("the setup commits");
    sim.model.land(
        MAIN,
        commit_of(&receipt),
        model::Rows::new(),
        Vec::new(),
        None,
    );
    sim.next_slot = 16;
}

/// One random operation; answers the branch whose rows it touched.
fn act(sim: &mut Sim, step: usize, trace: &mut Trace) -> Result<BranchId, Crash> {
    let choice = sim
        .rng
        .weighted(&[30, 6, 4, 6, 6, 4, 3, 3, 3, 1, 2, 4, 4, 4, 3, 2, 2, 3, 2, 2]);
    match choice {
        0 => edits::edit(sim, step, trace),
        1 => race::race(sim, step, trace),
        2 => history::fork(sim, step, trace),
        3 => history::merge(sim, step, trace),
        4 => history::undo(sim, step, trace),
        5 => history::redo(sim, step, trace),
        6 => history::replay(sim, step, trace, false),
        7 => history::replay(sim, step, trace, true),
        8 => branches::gesture(sim, step, trace),
        9 => branches::delete(sim, step, trace),
        10 => branches::share(sim, step, trace),
        11 => plane::grant(sim, step, trace),
        12 => plane::disclosed(sim, step, trace),
        13 => plane::keyed(sim, step, trace),
        14 => effects::drive(sim, step, trace),
        15 => effects::complete(sim, step, trace),
        16 => schedule::schedule(sim, step, trace),
        17 => schedule::fire(sim, step, trace),
        18 => {
            trace.op(step, "checkpoint");
            must(sim.home().checkpoint(), "checkpoint")?;
            Ok(MAIN)
        }
        _ => {
            trace.op(step, "power loss between steps, then a cold open");
            recovery::recover(sim, Crash::lost(), trace);
            Ok(MAIN)
        }
    }
}
