//! A commit that overruns its budget has no effect and says so, even when
//! the callback that overran hides the refusal and passes, or names a
//! failure of its own.

use std::collections::BTreeMap;
use std::num::NonZeroU64;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use worth_authz::FieldPolicy;
use worth_exec::{ChargedBytes, ExecutionBudget, ExecutionStop};
use worth_home::{CommitOutcome, Home};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::Stop;
use worth_relational::{
    AspectDecl, ChangeInputs, DerivedDecl, DerivedOutput, Error, InvariantDecl, InvariantRefusal,
    InvariantScope, Schema, SchemaBuilder, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::Value;

use super::fixture::{clock, config, SCOPE};
use super::formal_vectors::lean_vector;

const ITEM: TableId = TableId::new(12);
const SIZE: SchemaAspectId = SchemaAspectId::new(2);
const DOUBLED: SchemaAspectId = SchemaAspectId::new(3);
const FIRST: EntityId = EntityId::new(ITEM, 1, 0);

/// More than a commit of one row spends, and less than [`EXCESS`].
const CEILING: u64 = 1 << 20;
const EXCESS: u64 = 1 << 40;

#[derive(Clone, Copy, Debug)]
enum Callback {
    ChangedRows,
    Scope,
    Producer,
}

/// What the callback charges, and whether it then names a failure.
#[derive(Clone, Default)]
struct Script {
    units: Arc<AtomicU64>,
    fails: Arc<AtomicBool>,
}

impl Script {
    fn set(&self, units: u64, fails: bool) {
        self.units.store(units, Ordering::SeqCst);
        self.fails.store(fails, Ordering::SeqCst);
    }

    /// Hides what `charge` refused, and says whether to fail.
    fn overrun<E>(&self, charge: impl FnOnce(u64) -> Result<(), E>) -> bool {
        drop(charge(self.units.load(Ordering::SeqCst)));
        self.fails.load(Ordering::SeqCst)
    }

    fn decide<E>(&self, charge: impl FnOnce(u64) -> Result<(), E>) -> Result<(), InvariantRefusal> {
        match self.overrun(charge) {
            true => Err(InvariantRefusal("told to refuse".into())),
            false => Ok(()),
        }
    }
}

fn schema(callback: Callback, script: Script) -> SchemaBuilder {
    let schema =
        Schema::builder()
            .table(ITEM)
            .aspect(AspectDecl::field(SIZE, ITEM, FieldPolicy::Open));
    match callback {
        Callback::ChangedRows => {
            let inputs = ChangeInputs {
                watched: BTreeMap::from([(ITEM, vec![SIZE])]),
                reads: BTreeMap::new(),
                links: BTreeMap::new(),
            };
            let rule = InvariantDecl::changes("told", inputs, move |changes| {
                script.decide(|units| changes.charge(units))
            });
            schema.invariant(rule.unwrap())
        }
        Callback::Scope => schema.invariant(InvariantDecl::new(
            ("told", ITEM),
            &[SIZE],
            |changed| Ok(InvariantScope::Partition(changed.scope)),
            move |_, _, reads| {
                assert!(reads.lookups.is_none());
                script.decide(|units| (reads.charge)(units).ok_or(()))
            },
        )),
        Callback::Producer => schema
            .aspect(AspectDecl::field(DOUBLED, ITEM, FieldPolicy::Open))
            .derived(DerivedDecl::tracked(DOUBLED, move |reads, id| {
                let size = reads.get(id, SIZE)?;
                if script.overrun(|units| {
                    reads.with_work(|_, work| Ok(work.charge(units, ChargedBytes::ZERO)?))
                }) {
                    return Err(super::fixture::refused("told to refuse"));
                }
                let output = |size: Arc<[Value]>| DerivedOutput::Inline(size.to_vec());
                Ok(size.map_or(DerivedOutput::Absent, output))
            })),
    }
}

/// Commits the first row under [`CEILING`]; a refusal leaves the head alone.
fn insert(home: &Home) -> Result<(), Error> {
    let head = home.branch(MAIN).unwrap().head();
    let mut tx = home.begin(MAIN, None).unwrap();
    tx.set_budget(ExecutionBudget::bounded(
        NonZeroU64::new(CEILING).unwrap(),
        NonZeroU64::MAX,
    ));
    tx.insert(FIRST, 0, SCOPE).unwrap();
    tx.put(FIRST, SIZE, vec![Value::Int(1)]).unwrap();
    let outcome = home.commit(tx);
    let moved = home.branch(MAIN).unwrap().head() != head;
    match outcome {
        CommitOutcome::Committed(_) => {
            assert!(moved);
            Ok(())
        }
        CommitOutcome::ProvenNoEffect(refused) => {
            assert!(!moved);
            Err(refused)
        }
        CommitOutcome::Indeterminate(error) => panic!("{error:?}"),
    }
}

/// The model of `StoppedAttempt.lean` ends each commit as this home does: 0
/// landed, 1 refused by the callback, 2 stopped.
#[test]
fn hidden_overcharges_replay_the_proved_callback_vector() {
    let lean =
        include_str!("../../../../proofs/lean/composition/stopped_attempt/StoppedAttempt.lean");
    let mut observed = Vec::new();
    for callback in [Callback::ChangedRows, Callback::Scope, Callback::Producer] {
        for units in [1, EXCESS] {
            for fails in [false, true] {
                let script = Script::default();
                script.set(units, fails);
                let schema = schema(callback, script).build().unwrap();
                let home = Home::open(RamMedia::new(&RamDisk::new()), schema, config(&clock()));
                observed.push(
                    match insert(&home.unwrap().0).map_err(|e| e.interruption()) {
                        Ok(()) => 0,
                        Err(None) => 1,
                        Err(Some(_)) => 2,
                    },
                );
            }
        }
    }
    assert_eq!(observed, lean_vector::<u64>(lean, "callbackVector"));
}

#[test]
fn a_commit_whose_callback_hides_an_overcharge_has_no_effect_but_the_stop() {
    for callback in [Callback::ChangedRows, Callback::Scope, Callback::Producer] {
        let script = Script::default();
        let schema = schema(callback, script.clone()).build().unwrap();
        let home = Home::open(RamMedia::new(&RamDisk::new()), schema, config(&clock()))
            .unwrap()
            .0;
        for fails in [false, true] {
            script.set(EXCESS, fails);
            let refused = insert(&home).unwrap_err();
            assert_eq!(
                refused.interruption(),
                Some(Stop::Execution(ExecutionStop::BudgetExceeded)),
                "{callback:?} fails={fails}: {refused:?}"
            );
        }
        // Its own failure stands when the charge fits, and so does its pass.
        script.set(1, true);
        let refused = insert(&home).unwrap_err();
        assert_eq!(refused.interruption(), None, "{callback:?}: {refused:?}");
        let told = super::fixture::refused_for(&refused, "told to refuse")
            || refused.to_string().contains("told to refuse");
        assert!(told, "{refused}");
        script.set(1, false);
        insert(&home).unwrap();
    }
}

fn limit(units: u64) -> ExecutionBudget {
    ExecutionBudget::bounded(NonZeroU64::new(units).unwrap(), NonZeroU64::MAX)
}

fn first(home: &Home) -> worth_relational::Tx {
    let mut tx = home.begin(MAIN, None).unwrap();
    tx.insert(FIRST, 0, SCOPE).unwrap();
    tx.put(FIRST, SIZE, vec![Value::Int(7)]).unwrap();
    tx
}

#[test]
fn rehearsed_work_is_billed_once_or_recomputed_without_partial_spending() {
    use worth_exec::{issue_root_work, CancellationSource, ExecutionRequestPolicy};
    use worth_relational::settle_unsealed;
    for count in [2, 65537] {
        let mut serial = None;
        for workers in [1, 2, 8] {
            let policy =
                ExecutionRequestPolicy::Automatic(std::num::NonZeroUsize::new(workers).unwrap());
            let calls = Arc::new(AtomicU64::new(0));
            let ran = calls.clone();
            let program = Schema::builder()
                .table(ITEM)
                .aspect(AspectDecl::field(SIZE, ITEM, FieldPolicy::Open))
                .aspect(AspectDecl::field(DOUBLED, ITEM, FieldPolicy::Open))
                .derived(DerivedDecl::tracked(DOUBLED, move |reads, id| {
                    ran.fetch_add(1, Ordering::SeqCst);
                    let size = reads.get(id, SIZE)?;
                    for _ in 0..count {
                        reads.with_work(|_, work| Ok(work.charge(7, ChargedBytes::ZERO)?))?;
                    }
                    Ok(size.map_or(DerivedOutput::Absent, |v| DerivedOutput::Inline(v.to_vec())))
                }))
                .build()
                .unwrap();
            let home = Home::open(
                RamMedia::new(&RamDisk::new()),
                program,
                config(&clock()).workers(policy),
            )
            .unwrap()
            .0;
            // Rehearsals bind to the persisted graph of the opening head.
            let mut seed = home.begin(MAIN, None).unwrap();
            seed.insert(EntityId::new(ITEM, 2, 0), 0, SCOPE).unwrap();
            home.commit(seed).into_result().unwrap();
            calls.store(0, Ordering::SeqCst);
            let stop = CancellationSource::new();
            let mut trial = first(&home);
            let work = issue_root_work(policy, limit(CEILING), stop.token());
            settle_unsealed(&mut trial, &work).unwrap();
            let exact = work.ledger().work_units();
            assert_eq!(exact, 1 + count * 7);
            assert_eq!(calls.load(Ordering::SeqCst), 1);
            let offered = || {
                let mut tx = first(&home);
                assert!(tx.offer(trial.rehearsal().unwrap().clone()));
                tx
            };
            let mut next = offered();
            let replay = issue_root_work(policy, limit(exact), stop.token());
            settle_unsealed(&mut next, &replay).unwrap();
            assert_eq!(replay.ledger(), work.ledger());
            let after = if count == 2 { 1 } else { 2 };
            assert_eq!(calls.load(Ordering::SeqCst), after);
            let head = home.branch_head(MAIN).unwrap();
            let mut tx = offered();
            tx.limit_settlement(limit(exact - 1), stop.token());
            tx.limit_settlement(limit(CEILING), CancellationSource::new().token());
            let error = home.commit(tx).into_result().unwrap_err();
            let Error::Exec(error) = error else {
                panic!("{error:?}")
            };
            assert_eq!(
                error,
                worth_exec::Error::WorkCeilingReached { ceiling: exact - 1 }
            );
            assert_eq!(
                *serial.get_or_insert((error, replay.ledger())),
                (error, replay.ledger())
            );
            assert_eq!(home.branch_head(MAIN).unwrap(), head);
            assert_eq!(calls.load(Ordering::SeqCst), after + 1);
            let mut retry = offered();
            retry.limit_settlement(limit(exact), stop.token());
            assert!(home.commit(retry).into_result().unwrap().changed());
            assert_eq!(calls.load(Ordering::SeqCst), 2 * after);
        }
    }
}

#[test]
fn cancellation_inside_an_invariant_rolls_back_even_when_the_rule_passes() {
    use worth_exec::CancellationSource;
    let source = CancellationSource::new();
    let callback = source.clone();
    let program = Schema::builder()
        .table(ITEM)
        .aspect(AspectDecl::field(SIZE, ITEM, FieldPolicy::Open))
        .invariant(InvariantDecl::new(
            ("stop", ITEM),
            &[SIZE],
            |change| Ok(InvariantScope::Partition(change.scope)),
            move |_, _, _| {
                callback.cancel();
                Ok(())
            },
        ))
        .build()
        .unwrap();
    let home = Home::open(RamMedia::new(&RamDisk::new()), program, config(&clock()))
        .unwrap()
        .0;
    let head = home.branch_head(MAIN).unwrap();
    let mut tx = first(&home);
    tx.limit_settlement(limit(CEILING), source.token());
    tx.limit_settlement(limit(CEILING), CancellationSource::new().token());
    assert_eq!(
        home.commit(tx).into_result().unwrap_err().interruption(),
        Some(Stop::Execution(ExecutionStop::Cancelled))
    );
    assert_eq!(home.branch_head(MAIN).unwrap(), head);
    assert!(home.commit(first(&home)).into_result().unwrap().changed());
}
