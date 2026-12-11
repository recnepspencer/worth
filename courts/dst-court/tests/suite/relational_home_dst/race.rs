//! Racing writers: a transaction prepared at one head while another
//! commit lands, rebased by the writer fence or refused with a typed
//! conflict, never losing an update.

use dst_court::Trace;
use worth_id::{BranchId, EntityId};
use worth_relational::{ConflictReason, Error};
use worth_value::Value;

use super::classes::reads;
use super::model::changed;
use super::{commit_of, landed, must, Crash, Sim, CELL, FORMULA, TARGET, UNSEEN, VALUE};

use super::edits::{apply, apply_model, cell_fields, edit, of_table, Act};

/// A transaction prepared at one head while another commit lands: rebased
/// when the two wrote disjoint cells no derived output reads, refused when
/// they wrote one row.
pub(super) fn race(sim: &mut Sim, step: usize, trace: &mut Trace) -> Result<BranchId, Crash> {
    let branch = sim.branch();
    let base = (**sim.model.rows(branch)).clone();
    let cells = of_table(&base, CELL);
    if cells.len() < 2 {
        return edit(sim, step, trace);
    }
    let choose = |sim: &mut Sim| -> Vec<Act> {
        (0..sim.rng.range(1, 2))
            .map(|_| Act::Put {
                entity: *sim.rng.pick(&cells).expect("a pick from a non-empty pool"),
                aspect: VALUE,
                fields: cell_fields(sim, VALUE),
            })
            .collect()
    };
    let (mine, theirs) = (choose(sim), choose(sim));
    let touched = |acts: &[Act]| {
        acts.iter()
            .map(|act| {
                if let Act::Put { entity, .. } = act {
                    *entity
                } else {
                    unreachable!()
                }
            })
            .collect::<Vec<_>>()
    };
    let overlap = touched(&mine)
        .iter()
        .any(|entity| touched(&theirs).contains(entity));
    let mut landed_rows = base.clone();
    theirs
        .iter()
        .for_each(|act| apply_model(&mut landed_rows, act));
    // A write of the value a cell already holds changes nothing to race.
    let moved: Vec<EntityId> = touched(&theirs)
        .into_iter()
        .filter(|cell| base.get(&(*cell, VALUE.get())) != landed_rows.get(&(*cell, VALUE.get())))
        .collect();
    let overlap = overlap && touched(&mine).iter().any(|entity| moved.contains(entity));
    let dependents = |acts: &[Act]| -> Vec<EntityId> {
        let cells = touched(acts);
        of_table(&base, FORMULA).into_iter().filter(|formula| matches!(base.get(&(*formula, TARGET.get())).and_then(|f| f.first()), Some(Value::Entity(cell)) if cells.contains(cell) && reads(&base, *formula, *cell))).collect()
    };
    // The fence may refuse a disjoint rebase only when a derived output
    // depends on what either side wrote: it cannot then prove the rebased
    // commit leaves nothing to settle, and refusing is the documented answer.
    let derived = !dependents(&mine).is_empty() || !dependents(&theirs).is_empty();
    trace.op(step, format_args!("race on {branch:?} overlap={overlap} derived={derived} mine={mine:?} theirs={theirs:?}"));
    let mut tx = must(sim.home().begin(branch, None), "begin")?;
    for act in &mine {
        must(apply(&mut tx, act), "racing edit")?;
    }
    let mut after = sim.model.clone();
    after.advance(branch, UNSEEN, landed_rows.clone(), Vec::new(), None, None);
    let mut other = must(sim.home().begin(branch, None), "begin")?;
    for act in &theirs {
        must(apply(&mut other, act), "concurrent edit")?;
    }
    let receipt = landed(sim.home().commit(other, None), &after)?
        .unwrap_or_else(|error| panic!("concurrent edit refused: {error:?}"));
    sim.model.land(
        branch,
        commit_of(&receipt),
        landed_rows.clone(),
        Vec::new(),
        None,
    );
    // A transaction whose writes all restate its snapshot seals no delta,
    // so it is admitted without a commit and the concurrent value stands.
    let mut mine_alone = base.clone();
    mine.iter()
        .for_each(|act| apply_model(&mut mine_alone, act));
    let idle = changed(&base, &mine_alone).is_empty();
    let mut rebased = landed_rows.clone();
    mine.iter().for_each(|act| apply_model(&mut rebased, act));
    let mut after = sim.model.clone();
    after.advance(branch, UNSEEN, rebased.clone(), Vec::new(), None, None);
    match landed(sim.home().commit(tx, None), &after)? {
        Ok(receipt) if idle => {
            assert_eq!(
                commit_of(&receipt),
                None,
                "a transaction that restates its snapshot made a commit"
            );
            sim.model.land(branch, None, landed_rows, Vec::new(), None);
        }
        Ok(receipt) if !overlap => {
            sim.model
                .land(branch, commit_of(&receipt), rebased, Vec::new(), None)
        }
        Ok(_) => panic!(
            "a racing write of a row another commit wrote meanwhile was admitted (lost update)"
        ),
        Err(Error::Conflict(ConflictReason::WriteWrite | ConflictReason::ReadSetChanged))
            if overlap => {}
        Err(Error::Conflict(ConflictReason::ReadSetChanged)) if derived => {}
        Err(error) => panic!("a racing commit (overlap={overlap}) refused: {error:?}"),
    }
    Ok(branch)
}
