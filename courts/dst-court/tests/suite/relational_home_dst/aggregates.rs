//! Formulas contribute signed points to one of two buckets on their cell.
//! Compute the oracle from authored rows and the model's class edges.
use std::collections::BTreeMap;

use dst_court::Trace;
use worth_authz::Ability;
use worth_id::{EntityId, SchemaAspectId};
use worth_relational::{CommitOutcome, ConflictReason, Error, Home, ReadView, MAIN};
use worth_store::{FaultEffect, FaultPlan, MediaOp, RamMedia};
use worth_value::Value;

use super::edits::{apply, apply_model, intent, Act};
use super::model::{entities, entity_of, int_of, Rows};
use super::{
    classes, commit_of, config, int, landed, must, recovery, schema, Crash, Sim, ADMIN, CELL,
    FORMULA, PUBLIC, TARGET, UNSEEN,
};

pub(super) const PARENT: SchemaAspectId = SchemaAspectId::new(71);
pub(super) const BUCKET: SchemaAspectId = SchemaAspectId::new(72);
pub(super) const AMOUNT: SchemaAspectId = SchemaAspectId::new(73);
pub(super) const SUM: SchemaAspectId = SchemaAspectId::new(74);

pub(super) fn check(view: &ReadView, rows: &Rows) -> Result<(), Crash> {
    if !must(
        view.allows_on_branch(Ability::Enter),
        "aggregate branch access",
    )? {
        return Ok(());
    }
    let mut totals = BTreeMap::new();
    for (row, _) in entities(rows).filter(|(row, _)| row.table() == FORMULA) {
        let owner = entity_of(rows.get(&(row, classes::OWNER))).expect("formula owner");
        let bucket = int_of(rows.get(&(row, BUCKET.get())), 0).expect("bucket");
        let amount = int_of(rows.get(&(row, AMOUNT.get())), 0).expect("points");
        let (count, sum) = totals.entry((owner, bucket)).or_insert((0, 0i128));
        *count += 1;
        *sum += i128::from(amount);
    }
    for (owner, _) in entities(rows).filter(|(row, _)| row.table() == CELL) {
        for bucket in [0, 1] {
            let actual = must(view.group_total(view, 5, owner, bucket), "points total")?;
            assert_eq!(actual, totals.remove(&(owner, bucket)).unwrap_or_default());
        }
    }
    assert!(totals.is_empty(), "unaccounted contributions {totals:?}");
    Ok(())
}

fn switch(sim: &mut Sim, floor: bool, plan: FaultPlan, trace: &mut Trace) {
    trace.note(format_args!(
        "power loss and reopen with floor={floor}, {plan:?}"
    ));
    sim.process = None;
    sim.disk.crash();
    let (home, _) = Home::open(
        RamMedia::with_faults(&sim.disk, plan),
        schema((0, 1), floor),
        config(&sim.clock, &sim.pool),
    )
    .expect("compatible release");
    sim.process = Some(home);
}

fn change(sim: &mut Sim, acts: &[Act]) -> Result<(), Crash> {
    let mut rows = (**sim.model.rows(MAIN)).clone();
    let mut tx = must(sim.home().begin(MAIN, None), "points transaction")?;
    for act in acts {
        apply_model(&mut rows, act);
        must(apply(&mut tx, act), "points edit")?;
    }
    let mut after = sim.model.clone();
    after.advance(MAIN, UNSEEN, rows.clone(), Vec::new(), None, None);
    let receipt = landed(sim.home().commit(tx), &after)?.expect("points accepted");
    sim.model
        .land(MAIN, commit_of(&receipt), rows, Vec::new(), None);
    Ok(())
}

fn reconcile(sim: &mut Sim) {
    let receipt = sim.home().reconcile_branch(MAIN).expect("lawful points");
    let rows = (**sim.model.rows(MAIN)).clone();
    sim.model
        .land(MAIN, commit_of(&receipt), rows, Vec::new(), None);
    assert!(
        sim.home()
            .reconciliation_status()
            .expect("checked release")
            .all_reconciled
    );
}

fn seed_members(sim: &mut Sim, amount: i64, bucket: i64) -> [EntityId; 3] {
    let owner = sim.entity(CELL);
    let credit = sim.entity(FORMULA);
    let hold = sim.entity(FORMULA);
    let member = |entity, points| Act::Insert {
        entity,
        owner: Some(owner),
        scope: PUBLIC,
        aspects: vec![
            (TARGET, vec![Value::Entity(owner)]),
            (PARENT, vec![Value::Entity(owner)]),
            (BUCKET, int(bucket)),
            (AMOUNT, int(points)),
        ],
    };
    assert!(change(
        sim,
        &[
            Act::Insert {
                entity: owner,
                owner: None,
                scope: PUBLIC,
                aspects: Vec::new()
            },
            member(credit, amount),
            member(hold, 0),
        ]
    )
    .is_ok());
    [owner, credit, hold]
}

/// Keep these members live for subsequent edits, moves, forks and recovery.
pub(super) fn rollout(sim: &mut Sim, trace: &mut Trace) {
    let amount = sim.rng.range(2, 100) as i64;
    let bucket = sim.rng.index(2) as i64;
    trace.note(format_args!("points bucket={bucket} credit={amount}"));
    let [owner, credit, hold] = seed_members(sim, amount, bucket);
    let price = |entity, value| Act::Put {
        entity,
        aspect: AMOUNT,
        fields: int(value),
    };
    switch(sim, true, FaultPlan::none(), trace);
    reconcile(sim);
    let mut reader = sim.home().begin(MAIN, Some(ADMIN)).expect("points reader");
    assert_eq!(
        reader
            .group_total(SUM, owner, bucket)
            .expect("starting points"),
        (2, i128::from(amount))
    );
    reader.enqueue_effect(intent(1));
    assert!(change(sim, &[price(hold, -amount)]).is_ok());
    assert!(matches!(
        sim.home().commit(reader),
        CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::ReadSetChanged))
    ));
    assert!(sim.home().effects().expect("effect ledger").is_empty());
    sim.home().checkpoint().expect("checkpoint before rollback");

    // Open publishes two manifests. Cut the next replacement on either
    // side, after the rollback write is durable but before its reply.
    let edge = if sim.rng.chance(1, 2) {
        FaultEffect::CrashBefore
    } else {
        FaultEffect::CrashAfter
    };
    switch(
        sim,
        false,
        FaultPlan::crash_at(MediaOp::AtomicReplace, 3, edge),
        trace,
    );
    let cut = change(sim, &[price(credit, amount - 1)]).expect_err("lost publication reply");
    switch(sim, true, FaultPlan::none(), trace);
    assert!(recovery::settle(sim, &cut, trace).is_ok());
    assert_eq!(
        int_of(sim.model.rows(MAIN).get(&(credit, AMOUNT.get())), 0),
        Some(amount - 1)
    );
    assert_eq!(
        sim.home()
            .reconciliation_status()
            .expect("roll-forward")
            .pending,
        [MAIN]
    );
    assert!(matches!(
        sim.home().reconcile_branch(MAIN),
        Err(Error::RuleViolated { rule: "points", .. })
    ));
    assert!(change(sim, &[price(credit, amount)]).is_ok());
    assert_eq!(
        sim.home().reconciliation_status().expect("repair").pending,
        [MAIN]
    );
    reconcile(sim);
    sim.tally.note("floor rollback and recovery");
}
