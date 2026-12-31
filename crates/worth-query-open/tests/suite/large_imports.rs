//! An import larger than one page of the comparison it causes moves the
//! readings it touches and no other: what stays warm does not depend on
//! how much else a commit wrote.
use worth_query_decl::EntityRef;
use worth_query_host::{Home, Session};
use worth_query_open::RamDisk;

use super::fixture::{principal, EDITOR};
use super::one_job::{runs, AskOnce, SaveOnce};
use super::ordered_demands::program::{
    apply, assembly, observe, open, workers, Assembly, AssemblyOp, Board, Gauge, Kind, Measure,
    Report, Runs, Solid,
};

mod scale;

/// Past the 4,096 disclosed changes one page of a comparison holds.
const IMPORT: usize = 5_200;

/// Inserts `count` solids no reading names, each touching the next, and
/// whatever `also` writes, in one commit.
fn import(s: &Session<Assembly>, count: usize, also: Vec<AssemblyOp>) -> Vec<EntityRef<Solid>> {
    let mut ops = Vec::with_capacity(1 + also.len());
    ops.push(AssemblyOp::ImportChain {
        count: u32::try_from(count).unwrap(),
        link_chain: true,
    });
    ops.extend(also);
    apply(s, ops)
}

#[test]
fn an_import_of_five_thousand_rows_reruns_only_the_readings_it_touches() {
    let disk = RamDisk::new();
    let runs = Runs::default();
    let home = open(&disk, workers(4), &runs);
    let editor = principal(&home, "editor", EDITOR);
    let s = home.session(editor).unwrap();
    let board = Board::new(&s, runs.clone());
    let answer = home.save::<Report>(&s.pin().unwrap(), board.fan(true));
    let answer = answer.unwrap();
    assert_eq!(board.runs(), [1; 10]);
    import(&s, IMPORT, vec![]);
    // The durable answer alone, compared across the import from disk.
    drop(s);
    home.close().unwrap();
    drop(home);
    let home = open(&disk, workers(4), &runs);
    let s = home.session(editor).unwrap();
    assert_eq!(observe(&home, &s, &board, true), (0, [0; 10], answer));
    // Touched inside a second import, two children rerun and six do not.
    import(
        &s,
        IMPORT,
        vec![
            board.touch_op(Kind::EmptyRange),
            board.touch_op(Kind::Query),
        ],
    );
    let (parents, runs, moved) = observe(&home, &s, &board, true);
    assert_eq!((parents, runs), (1, [0, 0, 0, 1, 0, 0, 1, 0, 0, 0]));
    assert_ne!(moved, answer);
}

/// One question per row, each about its own row alone. The rows whose recipe
/// ran.
fn sweep(
    home: &Home<Assembly>,
    s: &Session<Assembly>,
    ids: &[EntityRef<Solid>],
) -> Vec<EntityRef<Solid>> {
    let pin = s.pin().unwrap();
    let ran = |id| {
        let ask = || pin.once::<Measure>(Gauge::Height(id)).unwrap();
        runs::<_, Measure, _>(home, &pin, ask).1 > 0
    };
    ids.iter().copied().filter(|&id| ran(id)).collect()
}

#[test]
fn a_change_beyond_the_first_page_of_a_comparison_still_moves_its_reading() {
    let (home, s) = assembly(workers(0));
    // Consecutive runs can land in either identity order. Put a full
    // page of changed rows before the watched rows by construction.
    let mut earlier = apply(
        &s,
        vec![AssemblyOp::ImportChain {
            count: u32::try_from(IMPORT + 64).unwrap(),
            link_chain: false,
        }],
    );
    earlier.sort_unstable();
    let ids = earlier.split_off(IMPORT);
    assert_eq!(sweep(&home, &s, &ids).len(), 64);
    let edited = [ids[0], ids[31], ids[63]];
    let updates: Vec<_> = earlier
        .iter()
        .chain(&edited)
        .map(|&id| AssemblyOp::SetSolidHeight { id, height: 8 })
        .collect();
    import(&s, IMPORT, updates);
    let ahead = earlier.iter().filter(|id| **id < ids[63]).count();
    assert!(ahead > 4_096, "only {ahead} changes precede the last edit");
    assert_eq!(sweep(&home, &s, &ids), edited);
    assert!(sweep(&home, &s, &ids).is_empty());
}
