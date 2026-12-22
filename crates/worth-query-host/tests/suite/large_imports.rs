//! An import larger than one page of the comparison it causes moves the
//! readings it touches and no other: what stays warm does not depend on
//! how much else a commit wrote.
use std::cell::Cell;

use worth_query_decl::EntityRef;
use worth_query_host::{Draft, EntityId, Error, Home, RamDisk, Reading, Session};

use super::fixture::{principal, EDITOR};
use super::ordered_demands::program::{
    assembly, edit, height, open, report, request, solid, workers, Assembly, Board, By, Contact,
    Edit, Kind, Measure, Report, Solid,
};

mod history_bounds;
mod scale;

/// Past the 4,096 disclosed changes one page of a comparison holds.
const IMPORT: usize = 5_200;

/// Inserts `count` solids no reading names, each touching the next, and
/// whatever `also` writes, in one commit.
fn import(
    s: &Session<Assembly>,
    count: usize,
    mut also: impl FnMut(&mut Draft<'_, Assembly, Edit>) -> Result<(), Error>,
) -> Vec<EntityRef<Solid>> {
    edit(s, |d| {
        let ids = (0..count)
            .map(|_| d.insert(solid(50., 9)))
            .collect::<Result<Vec<_>, _>>()?;
        for pair in ids.windows(2) {
            d.relate::<Contact>(pair[0], pair[1])?;
        }
        also(d)?;
        Ok(ids)
    })
}

/// The board's parent on the head: whether it ran, its children's runs and
/// its answer.
fn observe(home: &Home<Assembly>, s: &Session<Assembly>, board: &Board) -> (u64, [u64; 10], u64) {
    let mut parents = 0;
    let answer = request(s, |ctx| {
        home.produce_persisted::<Report>(ctx.snapshot(), report(), |c| {
            parents += 1;
            board.fan(c, By::Batch(ctx.work()))
        })
    })
    .unwrap();
    (parents, board.runs(), answer)
}

#[test]
fn an_import_of_five_thousand_rows_reruns_only_the_readings_it_touches() {
    let disk = RamDisk::new();
    let home = open(&disk, workers(4));
    let editor = principal(&home, "editor", EDITOR);
    let s = home.session(editor).unwrap();
    let board = Board::new(&s);
    let (_, runs, answer) = observe(&home, &s, &board);
    assert_eq!(runs, [1; 10]);
    import(&s, IMPORT, |_| Ok(()));
    // The durable answer alone, compared across the import from disk.
    drop(s);
    home.close().unwrap();
    drop(home);
    let home = open(&disk, workers(4));
    let s = home.session(editor).unwrap();
    assert_eq!(observe(&home, &s, &board), (0, [0; 10], answer));
    // Touched inside a second import, two children rerun and six do not.
    import(&s, IMPORT, |d| {
        board.touch_in(d, Kind::EmptyRange)?;
        board.touch_in(d, Kind::Query)
    });
    let (parents, runs, moved) = observe(&home, &s, &board);
    assert_eq!((parents, runs), (1, [0, 0, 0, 1, 0, 0, 1, 0, 0, 0]));
    assert_ne!(moved, answer);
    assert_eq!(home.memo_stats().unwrap().restarts, 0);
}

/// One reading per row, each on its own row alone; the rows whose reading ran.
fn sweep(s: &Session<Assembly>, ids: &[EntityRef<Solid>]) -> Vec<EntityId> {
    let pin = s.pin().unwrap();
    let ran = Cell::new(false);
    let mut moved = Vec::new();
    for &id in ids {
        ran.set(false);
        pin.produce::<Measure>(Reading::for_rows(b"alone", &[id.id()]), |c| {
            ran.set(true);
            height(c, id)
        })
        .unwrap();
        moved.extend(ran.get().then(|| id.id()));
    }
    moved
}

#[test]
fn a_change_beyond_the_first_page_of_a_comparison_still_moves_its_reading() {
    let (home, s) = assembly(workers(0));
    let mut ids = edit(&s, |d| {
        (0..64)
            .map(|_| d.insert(solid(50., 9)))
            .collect::<Result<Vec<_>, _>>()
    });
    ids.sort_unstable();
    assert_eq!(sweep(&s, &ids).len(), 64);
    let restarts = home.memo_stats().unwrap().restarts;
    let edited = [ids[0], ids[31], ids[63]];
    let imported = import(&s, IMPORT, |d| {
        (edited.iter()).try_for_each(|&id| d.set(id, Solid::HEIGHT, 8))
    });
    // A comparison walks rows in identity order.
    let ahead = imported.iter().filter(|id| **id < ids[63]).count();
    assert!(ahead > 4_096, "only {ahead} changes precede the last edit");
    assert_eq!(sweep(&s, &ids), edited.map(|id| id.id()));
    assert_eq!(home.memo_stats().unwrap().restarts, restarts);
    assert!(sweep(&s, &ids).is_empty());
}
