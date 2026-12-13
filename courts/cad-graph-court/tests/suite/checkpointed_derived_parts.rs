//! One checkpoint persists the derived parts of every live branch, each
//! built for the pass and dropped before the next is built, so a later
//! branch's nodes may be allocated where an earlier branch's were. Forks
//! of one head stamp their rows alike, so a sibling's parts would hydrate
//! unrefused and record the sibling's reads; each fork must still reopen
//! on its own, so an edit to the cell its formula reads rewrites its
//! output.

use cad_graph_court::{reader, READER};
use worth_home::{ForkNote, Home};
use worth_id::{BranchId, EntityId};
use worth_relational::{DurabilityPolicy, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

use super::excel_derived::{
    cell, chase, home, int, on_sheet, sheet, Calls, FORMULA, RESULT, TARGET, VALUE,
};

const FORKS: usize = 4;

fn result_on(home: &Home, branch: BranchId, formula: EntityId) -> i64 {
    let row = home
        .view(branch, READER, None)
        .unwrap()
        .get(formula, RESULT)
        .unwrap();
    row.map_or(0, |row| match row.fields()[0].value() {
        Some(Value::Int(value)) => *value,
        _ => 0,
    })
}

fn sheet_home(disk: &RamDisk) -> Home {
    home(sheet((&Calls::default(), chase), None), disk)
}

#[test]
fn every_reopened_fork_settles_on_its_own_checkpointed_derived_parts() {
    let disk = RamDisk::new();
    // `MAIN`: one cell per fork and a formula on none of them, checkpointed
    // and reopened so `MAIN`'s parts are cold at the next checkpoint.
    let (cells, formula) = {
        let home = sheet_home(&disk);
        let (made, _) = home
            .act(MAIN, |tx| {
                reader(tx)?;
                let cells = (0..FORKS as i64)
                    .map(|at| cell(tx, 1, 100 + at))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok((cells, on_sheet(tx, FORMULA, 1)?))
            })
            .unwrap();
        home.checkpoint().unwrap();
        made
    };
    // Each fork points the formula at its own cell; only the forks' graphs
    // are live when the checkpoint persists their parts.
    let forks: Vec<BranchId> = {
        let home = sheet_home(&disk);
        let forks = (0..FORKS)
            .map(|at| {
                let fork = home
                    .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
                    .unwrap();
                home.act(fork, |tx| {
                    tx.put(formula, TARGET, vec![Value::Entity(cells[at])])
                })
                .unwrap();
                assert_eq!(result_on(&home, fork, formula), 100 + at as i64);
                fork
            })
            .collect();
        home.checkpoint().unwrap();
        forks
    };
    let home = sheet_home(&disk);
    for (at, fork) in forks.iter().enumerate() {
        let edited = 500 + at as i64;
        home.act(*fork, |tx| tx.put(cells[at], VALUE, int(edited)))
            .unwrap();
        assert_eq!(
            result_on(&home, *fork, formula),
            edited,
            "fork {at} reopened on parts that do not read its own cell"
        );
    }
}
