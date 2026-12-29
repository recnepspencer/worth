//! A commit that overruns its budget has no effect and says so, even when
//! the callback that overran hides the refusal and passes, or names a
//! failure of its own.

use std::collections::BTreeMap;
use std::num::NonZeroU64;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use worth_authz::FieldPolicy;
use worth_exec::{ExecutionBudget, ExecutionStop};
use worth_home::{CommitOutcome, Home};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{
    AspectDecl, ChangeInputs, DerivedDecl, DerivedOutput, Error, InvariantDecl, InvariantRefusal,
    InvariantScope, Schema, SchemaBuilder, Unproduced, MAIN,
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
                if script.overrun(|units| reads.charge(units)) {
                    return Err(Unproduced::refused("told to refuse"));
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
                observed.push(match insert(&home.unwrap().0).map_err(|e| e.stop()) {
                    Ok(()) => 0,
                    Err(None) => 1,
                    Err(Some(_)) => 2,
                });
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
                refused.stop(),
                Some(ExecutionStop::BudgetExceeded),
                "{callback:?} fails={fails}: {refused:?}"
            );
        }
        // Its own failure stands when the charge fits, and so does its pass.
        script.set(1, true);
        let refused = insert(&home).unwrap_err();
        assert_eq!(refused.stop(), None, "{callback:?}: {refused:?}");
        assert!(refused.to_string().contains("told to refuse"), "{refused}");
        script.set(1, false);
        insert(&home).unwrap();
    }
}
