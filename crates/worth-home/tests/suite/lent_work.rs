//! Work lent to a producer spends the commit's own budget, up to its exact
//! limit and its highest transient demand, and a stop in the middle of a
//! producer's arithmetic leaves the home as it was. How many workers settle
//! never shows, in the refusal or in the ledger.

use std::collections::BTreeMap;
use std::num::{NonZeroU64, NonZeroUsize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use worth_authz::FieldPolicy;
use worth_exec::{
    issue_root_work, CancellationSource, ChargedBytes, Error as Stop, ExecutionBudget,
    ExecutionRequestPolicy, ExecutionStop, Reading, Usage, Work, WorkLedger,
};
use worth_home::Home;
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{
    settle_unsealed, AspectDecl, DerivedDecl, DerivedOutput, Error, Observed, ProducerStop, Reach,
    Schema, Tx, Unproduced, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::Value;

use super::fixture::{clock, config, refused, SCOPE};
use super::staged_derived_blobs::image;

const ITEM: TableId = TableId::new(12);
const SIZE: SchemaAspectId = SchemaAspectId::new(2);
/// Each stage reads the one before it, so they settle in turn.
const STAGES: [SchemaAspectId; 3] = [
    SchemaAspectId::new(3),
    SchemaAspectId::new(4),
    SchemaAspectId::new(5),
];
const AMPLE: (u64, u64) = (1 << 30, 1 << 30);

/// What one stage does for one row with the work it is lent, and what it
/// refuses with once the work is back.
type Lent = dyn Fn(usize, EntityId, &Work) -> Result<Answered, ProducerStop> + Send + Sync;
type Answered = Result<(), Unproduced>;

struct Bench {
    home: Home,
    disk: RamDisk,
    policy: ExecutionRequestPolicy,
    /// Callbacks that got past their inputs, by stage.
    runs: Arc<[AtomicU64; 3]>,
}

/// A home whose first `stages` stages each run `lent`, seeded with one row
/// so that a rehearsal has a persisted opening head to bind to.
fn bench(workers: usize, stages: usize, lent: Arc<Lent>) -> Bench {
    let runs = Arc::new([const { AtomicU64::new(0) }; 3]);
    let mut schema =
        Schema::builder()
            .table(ITEM)
            .aspect(AspectDecl::field(SIZE, ITEM, FieldPolicy::Open));
    for (stage, output) in STAGES.into_iter().enumerate().take(stages) {
        let input = if stage == 0 { SIZE } else { STAGES[stage - 1] };
        let (ran, lent) = (runs.clone(), lent.clone());
        let producer = DerivedDecl::tracked(output, move |reads, id| {
            let Some(size) = reads.get(id, input)? else {
                return Ok(DerivedOutput::Absent);
            };
            ran[stage].fetch_add(1, Ordering::SeqCst);
            reads.with_work(|_, work| lent(stage, id, work))??;
            Ok(DerivedOutput::Inline(size.to_vec()))
        });
        schema = schema
            .aspect(AspectDecl::field(output, ITEM, FieldPolicy::Open))
            .derived(producer.observes(Observed::Aspect(input), Reach::Settled));
    }
    let disk = RamDisk::new();
    let policy = ExecutionRequestPolicy::Automatic(NonZeroUsize::new(workers).unwrap());
    let config = config(&clock()).workers(policy);
    let schema = schema.build().unwrap();
    let home = Home::open(RamMedia::new(&disk), schema, config).unwrap().0;
    let mut seed = home.begin(MAIN, None).unwrap();
    seed.insert(EntityId::new(ITEM, 1000, 0), 0, SCOPE).unwrap();
    home.commit(seed).into_result().unwrap();
    Bench {
        home,
        disk,
        policy,
        runs,
    }
}

fn limit((units, bytes): (u64, u64)) -> ExecutionBudget {
    ExecutionBudget::bounded(
        NonZeroU64::new(units).unwrap(),
        NonZeroU64::new(bytes).unwrap(),
    )
}

/// What ended a request: its stop, or nothing but a refusal.
fn ending(result: Result<(), Error>) -> Result<(), Option<Stop>> {
    result.map_err(|error| match error {
        Error::Exec(stop) => Some(stop),
        other => {
            assert_eq!(other.interruption(), None, "{other:?}");
            None
        }
    })
}

impl Bench {
    fn insert(&self, rows: std::ops::Range<u64>) -> Tx {
        self.insert_sized(rows, 7)
    }

    fn insert_sized(&self, rows: std::ops::Range<u64>, size: i64) -> Tx {
        let mut tx = self.home.begin(MAIN, None).unwrap();
        for index in rows {
            let id = EntityId::new(ITEM, index, 0);
            tx.insert(id, 0, SCOPE).unwrap();
            tx.put(id, SIZE, vec![Value::Int(size)]).unwrap();
        }
        tx
    }

    fn settle(
        &self,
        tx: &mut Tx,
        budget: (u64, u64),
        stop: &CancellationSource,
    ) -> (Result<(), Option<Stop>>, WorkLedger) {
        let work = issue_root_work(self.policy, limit(budget), stop.token());
        let ended = ending(settle_unsealed(tx, &work));
        (ended, work.ledger())
    }

    fn commit(
        &self,
        mut tx: Tx,
        budget: (u64, u64),
        stop: &CancellationSource,
    ) -> Result<(), Option<Stop>> {
        tx.limit_settlement(limit(budget), stop.token());
        ending(self.home.commit(tx).into_result().map(drop))
    }

    fn runs(&self) -> [u64; 3] {
        std::array::from_fn(|stage| self.runs[stage].load(Ordering::SeqCst))
    }

    /// The head and every stored byte.
    fn state(&self) -> (worth_relational::BranchHead, BTreeMap<String, Vec<u8>>) {
        (self.home.branch_head(MAIN).unwrap(), image(&self.disk))
    }
}

/// A meter that grants what fits and carries on past what does not.
fn meter(work: &Work, requests: &[u64]) -> Result<(), Stop> {
    work.lend(|loan| {
        let (mut spent, mut asked) = (Usage::default(), Usage::default());
        for request in requests.chunks(3) {
            let [units, bytes, granted]: [u64; 3] = request.try_into().unwrap();
            let units = spent.units + units;
            let bytes = ChargedBytes::new(spent.bytes.get() + bytes);
            asked.units = asked.units.max(units);
            asked.bytes = asked.bytes.max(bytes);
            let fits =
                units <= loan.unit_ceiling().unwrap() && bytes <= loan.byte_ceiling().unwrap();
            if granted == 1 && fits {
                spent = Usage { units, bytes };
            }
        }
        (Reading::of_meter(spent, asked).unwrap(), ())
    })
}

fn rows(lean: &str, name: &str) -> Vec<Vec<u64>> {
    let (_, rows) = lean
        .split_once(&format!("def {name} : List (List Nat) := ["))
        .unwrap();
    let rows: Vec<Vec<u64>> = (rows.split_once("\n]").unwrap().0.trim().lines())
        .map(|row| {
            let row = row.trim().trim_end_matches(',');
            let row = row.strip_prefix('[').unwrap().strip_suffix(']').unwrap();
            row.split(',').map(|n| n.trim().parse().unwrap()).collect()
        })
        .collect();
    assert!(!rows.is_empty());
    rows
}

const DETERMINISM: &str =
    include_str!("../../../../proofs/lean/exec_determinism/ExecDeterminism.lean");
const SETTLEMENT: &str =
    include_str!("../../../../proofs/lean/composition/producer_settlement/ProducerSettlement.lean");
const STOPPED: &str =
    include_str!("../../../../proofs/lean/composition/stopped_attempt/StoppedAttempt.lean");

/// A stage pays one unit of the platform's own to read its input.
const READ: u64 = 1;

#[test]
fn meters_lent_a_commits_work_replay_the_proved_vector() {
    for row in rows(DETERMINISM, "lendVectors") {
        let (header, requests) = row.split_at(8);
        let [units, bytes, x, y, code, expected, total, memory]: [u64; 8] =
            header.try_into().unwrap();
        for workers in [1, 2, 8] {
            let requests = requests.to_vec();
            let bench = bench(
                workers,
                1,
                Arc::new(move |_, _, work| {
                    work.charge(x, ChargedBytes::new(y))?;
                    meter(work, &requests)?;
                    match code {
                        0 => Ok(Err(refused("told to refuse"))),
                        _ => Ok(Ok(())),
                    }
                }),
            );
            let budget = (units + READ, bytes);
            let ended = match expected {
                0 => Err(None),
                1 => Err(Some(Stop::WorkCeilingReached { ceiling: budget.0 })),
                2 => Err(Some(Stop::ByteCeilingReached { ceiling: bytes })),
                _ => Ok(()),
            };
            let open = CancellationSource::new();
            let (answer, ledger) = bench.settle(&mut bench.insert(1..2), budget, &open);
            assert_eq!(answer, ended, "{row:?} under {workers}");
            assert_eq!(
                (ledger.work_units(), ledger.charged_bytes().get()),
                (total + READ, memory),
                "{row:?} under {workers}"
            );
            let before = bench.state();
            assert_eq!(bench.commit(bench.insert(1..2), budget, &open), ended);
            assert_eq!(bench.state() == before, ended.is_err(), "{row:?}");
        }
    }
}

/// The first stage pays the prefix of a vector and the second runs its tree.
/// A rehearsal is taken up where the proof admits it, and there alone.
#[test]
fn rehearsed_trees_are_adopted_by_a_commit_exactly_where_proved() {
    for row in rows(DETERMINISM, "treeVectors") {
        let [units, bytes, prior, x, y, a, d, q, adopted, total, span, memory]: [u64; 12] =
            row.clone().try_into().unwrap();
        let mut serial = None;
        for workers in [1, 2, 8] {
            let bench = bench(
                workers,
                2,
                Arc::new(move |stage, _, work| {
                    if stage == 0 {
                        return Ok(Ok(work.charge(2, ChargedBytes::new(prior))?));
                    }
                    work.nested(limit((8, 104)), |scope| {
                        scope.map_ordered(&[false, true], |piece, &loan| match loan {
                            true => meter(piece, &[y, d, 1, 0, q - d, 0]),
                            false => piece.charge(x, ChargedBytes::new(a)),
                        })
                    })?;
                    work.checkpoint()?;
                    Ok(Ok(work.charge(1, ChargedBytes::new(3))?))
                }),
            );
            let budget = (units + 2 * READ, bytes);
            let open = CancellationSource::new();
            let mut trial = bench.insert(1..2);
            bench.settle(&mut trial, AMPLE, &open).0.unwrap();
            let offered = || {
                let mut tx = bench.insert(1..2);
                assert!(tx.offer(trial.rehearsal().unwrap().clone()));
                tx
            };
            let runs = bench.runs();
            let replayed = bench.settle(&mut offered(), budget, &open);
            let ran = [runs[0], runs[1] + u64::from(adopted == 0), 0];
            assert_eq!(bench.runs(), ran, "{row:?} under {workers}");
            assert_eq!(
                replayed,
                bench.settle(&mut bench.insert(1..2), budget, &open),
                "{row:?} under {workers}"
            );
            assert_eq!(*serial.get_or_insert(replayed), replayed);
            assert_eq!(replayed.0.is_ok(), adopted == 1);
            if adopted == 1 {
                let ledger = replayed.1;
                assert_eq!(
                    [
                        ledger.work_units(),
                        ledger.span_units(),
                        ledger.charged_bytes().get()
                    ],
                    [total + 2 * READ, span + 2 * READ, memory]
                );
            }
            let before = bench.state();
            assert_eq!(bench.commit(offered(), budget, &open), replayed.0);
            assert_eq!(bench.state() == before, adopted == 0, "{row:?}");
        }
    }
}

/// Two rows settle beside nothing kept, beside bills of the same rows, and
/// beside bills of rows that held something else. Each row of the vector is
/// that, the ceilings, how the settlement ended, what it spent, how many
/// outputs it stored and how many callbacks one worker ran.
#[test]
fn kept_bills_and_limits_replay_the_proved_settlement_vector() {
    for row in rows(SETTLEMENT, "settlementVector") {
        let [kept, units, bytes, code, spent, held, stored, callbacks]: [u64; 8] =
            row.clone().try_into().unwrap();
        for workers in [1, 2, 8] {
            let bench = bench(
                workers,
                1,
                Arc::new(|_, _, work| {
                    work.charge(3, ChargedBytes::new(4))?;
                    Ok(Ok(meter(work, &[2, 0, 1, 3, 100, 0])?))
                }),
            );
            let (open, budget) = (CancellationSource::new(), (units + 2 * READ, bytes));
            let mut earlier = bench.insert_sized(1..3, if kept == 2 { 8 } else { 7 });
            bench.settle(&mut earlier, AMPLE, &open).0.unwrap();
            let draft = || {
                let mut tx = bench.insert(1..3);
                if kept != 0 {
                    assert!(tx.offer(earlier.rehearsal().unwrap().clone()));
                }
                tx
            };
            let before = bench.runs();
            let (answer, ledger) = bench.settle(&mut draft(), budget, &open);
            // Speculation may run a callback more than once.
            if workers == 1 {
                assert_eq!(bench.runs()[0] - before[0], callbacks, "{row:?}");
            }
            let reached = if spent == 5 { 1 } else { 2 };
            assert_eq!(
                (ledger.work_units(), ledger.charged_bytes().get()),
                (spent + reached * READ, held),
                "{row:?} under {workers}"
            );
            assert_eq!(answer.is_err(), code == 2, "{row:?} under {workers}");
            assert_eq!(bench.commit(draft(), budget, &open), answer);
            let mut view = bench.home.begin(MAIN, None).unwrap();
            let landed = (1..3)
                .filter(|&slot| {
                    let id = EntityId::new(ITEM, slot, 0);
                    view.exists(id).unwrap() && view.get(id, STAGES[0]).unwrap().is_some()
                })
                .count();
            assert_eq!(landed as u64, stored, "{row:?} under {workers}");
        }
    }
}

/// How a producer handles the work it is lent, by the numbers the vector
/// gives each way.
fn handled(way: u64, units: u64, work: &Work) -> Result<Answered, ProducerStop> {
    let charge = |units| work.charge(units, ChargedBytes::ZERO);
    let scope = || {
        work.nested(limit((2, 1)), |scope| {
            scope.charge(units, ChargedBytes::ZERO)
        })
    };
    match way {
        0 => Ok(Ok(charge(units)?)),
        1 => {
            let _hidden = charge(units);
            Ok(Ok(()))
        }
        2 => {
            let _hidden = charge(units);
            Ok(Err(refused("told to refuse")))
        }
        3 => {
            let _hidden = charge(units);
            Ok(Ok(charge(1)?))
        }
        4 => {
            let _handled = scope();
            Ok(Ok(()))
        }
        5 => Ok(Ok(scope()?)),
        way => panic!("no way {way}"),
    }
}

/// Each row: the way, what it charges, how the commit ends (0 landed, 1
/// refused, 2 stopped), and what it spent.
#[test]
fn handling_lent_work_replays_the_proved_vector() {
    for row in rows(STOPPED, "lentWorkVector") {
        let [way, units, code, spent]: [u64; 4] = row.clone().try_into().unwrap();
        for workers in [1, 8] {
            let bench = bench(
                workers,
                1,
                Arc::new(move |_, _, work| handled(way, units, work)),
            );
            let budget = (5 + READ, 1);
            let open = CancellationSource::new();
            let (answer, ledger) = bench.settle(&mut bench.insert(1..2), budget, &open);
            let ended = match answer {
                Ok(()) => 0,
                Err(None) => 1,
                Err(Some(_)) => 2,
            };
            assert_eq!(
                [ended, ledger.work_units()],
                [code, spent + READ],
                "{row:?}"
            );
            let before = bench.state();
            assert_eq!(bench.commit(bench.insert(1..2), budget, &open), answer);
            assert_eq!(bench.state() == before, code != 0, "{row:?}");
        }
    }
}

const ROWS: u64 = 6;
const STEPS: u64 = 6;
/// What all but the last stage of the last row keeps, and what a transient
/// demand there asks for beside it: 104 bytes in all.
const KEPT: u64 = ROWS * 3 * STEPS / 2;
const PEAK: u64 = 104;

/// Several charges, then a loan that asks for more than it keeps. `at` tells
/// each step before it charges.
fn arithmetic((stage, row): (usize, u64), work: &Work, at: impl Fn(u64)) -> Result<(), Stop> {
    for step in 0..STEPS {
        at(step);
        work.charge(3 + step, ChargedBytes::new(step % 2))?;
    }
    let spike = match (stage, row) {
        (2, ROWS) => PEAK - KEPT,
        _ => 1,
    };
    meter(work, &[1, 0, 1, 0, spike, 0])
}

#[test]
fn a_stop_mid_arithmetic_leaves_no_trace() {
    let mut serial = Vec::new();
    for workers in [1, 2, 8] {
        let armed: Arc<Mutex<Option<(usize, u64, CancellationSource)>>> = Arc::default();
        let trigger = armed.clone();
        let bench = bench(
            workers,
            3,
            Arc::new(move |stage, id, work| {
                let row = id.slot();
                let answered = arithmetic((stage, row), work, |step| {
                    // The first row of a stage is the first settled, however
                    // many of the others run beside it.
                    if let Some((at, when, stop)) = &*trigger.lock().unwrap()
                        && (row, *at, *when) == (1, stage, step)
                    {
                        stop.cancel();
                    }
                });
                // Every second row hides what stopped it.
                match row % 2 {
                    0 => Ok(Ok(answered?)),
                    _ => Ok(Ok(())),
                }
            }),
        );
        let mut seen = Vec::new();
        let open = CancellationSource::new();
        let (ended, ledger) = bench.settle(&mut bench.insert(1..ROWS + 1), AMPLE, &open);
        ended.unwrap();
        let exact = ledger.work_units();
        assert_eq!(ledger.charged_bytes().get(), KEPT);
        seen.push((Ok(()), ledger));

        // One unit or one transient byte short stops; exactly enough lands.
        let short = [
            (
                (exact - 1, PEAK),
                Stop::WorkCeilingReached { ceiling: exact - 1 },
            ),
            (
                (exact, PEAK - 1),
                Stop::ByteCeilingReached { ceiling: PEAK - 1 },
            ),
        ];
        let before = bench.state();
        for (budget, stop) in short {
            let refused = bench.settle(&mut bench.insert(1..ROWS + 1), budget, &open);
            assert_eq!(refused.0, Err(Some(stop)), "{workers} workers");
            seen.push(refused);
            let commit = bench.commit(bench.insert(1..ROWS + 1), budget, &open);
            assert_eq!(commit, Err(Some(stop)), "{workers} workers");
        }
        assert!(bench.state() == before);

        // A seeded walk that meets every charge of the first row.
        for seed in 0..50 {
            let point = seed * 7 % (3 * STEPS);
            let (stage, step) = ((point / STEPS) as usize, point % STEPS);
            let arm = || {
                let stop = CancellationSource::new();
                *armed.lock().unwrap() = Some((stage, step, stop.clone()));
                stop
            };
            let stopped = bench.settle(&mut bench.insert(1..ROWS + 1), AMPLE, &arm());
            let stop = stopped.0.unwrap_err().unwrap();
            assert_eq!(stop.stop(), ExecutionStop::Cancelled);
            assert_eq!(
                bench.commit(bench.insert(1..ROWS + 1), AMPLE, &arm()),
                Err(Some(stop)),
                "stage {stage} step {step} under {workers}"
            );
            seen.push(stopped);
        }
        assert!(bench.state() == before);
        *armed.lock().unwrap() = None;

        let landed = bench.commit(bench.insert(1..ROWS + 1), (exact, PEAK), &open);
        assert_eq!(landed, Ok(()), "{workers} workers");
        assert!(bench.state() != before);
        if serial.is_empty() {
            serial = seen;
        } else {
            assert_eq!(serial, seen, "{workers} workers");
        }
    }
}
