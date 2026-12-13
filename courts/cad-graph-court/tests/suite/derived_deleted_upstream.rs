//! An output that followed a pointer settles again when the entity it
//! points at is deleted — directly, through another output, and across a
//! checkpoint and reopen: it never keeps a value read from a dead entity.

use cad_graph_court::reader;
use worth_home::Home;
use worth_id::EntityId;
use worth_relational::MAIN;
use worth_store::RamDisk;
use worth_value::Value;

use super::excel_derived::{
    cell, chase, home, on_sheet, scaled, sheet, shown, Calls, FORMULA, RESULT, STAGE, STAGED,
    TARGET, UPSTREAM,
};

/// A cell `7`, a formula on it and a stage on the formula.
fn chain(disk: &RamDisk) -> (Home, [EntityId; 3]) {
    let calls = (Calls::default(), Calls::default());
    let home = home(sheet((&calls.0, chase), Some((&calls.1, scaled))), disk);
    let (chain, _) = home
        .act(MAIN, |tx| {
            reader(tx)?;
            let target = cell(tx, 1, 7)?;
            let formula = on_sheet(tx, FORMULA, 1)?;
            tx.put(formula, TARGET, vec![Value::Entity(target)])?;
            let stage = on_sheet(tx, STAGE, 1)?;
            tx.put(stage, UPSTREAM, vec![Value::Entity(formula)])?;
            Ok([target, formula, stage])
        })
        .unwrap();
    (home, chain)
}

#[test]
fn deleting_the_entity_a_chain_points_at_settles_every_output_downstream() {
    let (home, [target, formula, stage]) = chain(&RamDisk::new());
    assert_eq!(shown(&home, stage, STAGED), 700);
    let (_, receipt) = home.act(MAIN, |tx| tx.delete(target).map(drop)).unwrap();
    assert_eq!(receipt.derived().evaluated, 2, "formula and stage settled");
    assert_eq!(
        shown(&home, formula, RESULT),
        0,
        "no value of a dead entity"
    );
    assert_eq!(shown(&home, stage, STAGED), 0);
}

#[test]
fn deleting_the_pointed_at_entity_after_a_reopen_settles_the_chain_again() {
    let disk = RamDisk::new();
    let [target, formula, stage] = {
        let (first, chain) = chain(&disk);
        first.checkpoint().unwrap();
        chain
    };
    let calls = (Calls::default(), Calls::default());
    let home = home(sheet((&calls.0, chase), Some((&calls.1, scaled))), &disk);
    home.act(MAIN, |tx| tx.delete(target).map(drop)).unwrap();
    assert_eq!(shown(&home, formula, RESULT), 0);
    assert_eq!(shown(&home, stage, STAGED), 0);
}
