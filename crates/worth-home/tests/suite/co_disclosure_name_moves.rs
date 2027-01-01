//! A name reaches a derived output only while every entity holding it, or
//! that last held it, is disclosed with the output's subject. Deleting a
//! retired name's last holder takes the name out of its sheet, and a part
//! of a split withheld from a sheet shows the sheet's readers only that it
//! lives: moving that part between withheld holders runs none of them. A
//! program that drops the class discloses each cell with itself alone,
//! from the first commit under it.

use worth_relational::{NameInput, NameSpec, NamingBatch, OfEntity, SplitPosture, MAIN};
use worth_store::RamDisk;

use super::co_disclosure_world::{cell, int, VALUE};
use super::co_disclosure_world::{named_cell, observer, World, CELL, CELLS, NAMED, PARTS};
use super::fixture::{clock, SCOPE};

#[test]
fn a_retired_name_leaves_its_readers_sheet_with_its_last_holder() {
    let world = World::new();
    let (kept, name, observing) = world.act(|tx| {
        let (kept, name) = named_cell(tx, 1, SCOPE, "kept")?;
        *world.held.lock().unwrap() = Some(name);
        Ok((kept, name, observer(tx, 1, kept)?))
    });
    assert_eq!(world.shown(observing, NAMED), 11, "named, and resolved");
    let mut batch = NamingBatch::<OfEntity>::new();
    batch.retire(NameInput::Existing(name));
    world.act(|tx| tx.name(&batch));
    assert_eq!(
        world.shown(observing, NAMED),
        -1,
        "retired where its last holder stands"
    );
    // The deletion writes no lineage: only the holder's owner edge goes.
    world.act(|tx| tx.delete(kept).map(drop));
    assert_eq!(
        world.shown(observing, NAMED),
        -2,
        "with its last holder gone from the sheet, the name reads as never born"
    );
}

#[test]
fn a_withheld_part_keeps_a_split_ambiguous_wherever_it_moves_until_it_retires() {
    let world = World::new();
    let (observing, withheld, elsewhere) = world.act(|tx| {
        let spec = NameSpec::new(PARTS, b"parent");
        let (parent, name, _) = tx.create_named(CELL, 1, SCOPE, &spec)?;
        CELLS.adopt(tx, parent, 1, SCOPE)?;
        let seen = CELLS.create(tx, 1, SCOPE)?;
        let [held, elsewhere] = [CELLS.create(tx, 2, SCOPE)?, CELLS.create(tx, 2, SCOPE)?];
        let mut batch = NamingBatch::<OfEntity>::new();
        let parts = [(1, seen), (2, held)];
        batch.split(NameInput::Existing(name), SplitPosture::MintNew, &parts);
        let split = tx.name(&batch)?.remove(0);
        *world.held.lock().unwrap() = Some(name);
        Ok((observer(tx, 1, seen)?, split[1], elsewhere))
    });
    assert_eq!(
        world.shown(observing, NAMED),
        10,
        "the seen part is named, and the split stays ambiguous"
    );
    let mut batch = NamingBatch::<OfEntity>::new();
    batch.preserve(NameInput::Existing(withheld), elsewhere);
    let (_, moved) = world
        .home
        .act(MAIN, |tx| tx.name(&batch))
        .expect("the withheld part moves");
    assert_eq!(moved.derived().evaluated, 0, "{:?}", moved.derived());
    assert_eq!(world.shown(observing, NAMED), 10);
    let mut batch = NamingBatch::<OfEntity>::new();
    batch.retire(NameInput::Existing(withheld));
    world.act(|tx| tx.name(&batch));
    assert_eq!(
        world.shown(observing, NAMED),
        11,
        "with the withheld part retired, the seen part is all that remains"
    );
}

#[test]
fn a_program_dropping_the_class_takes_every_name_out_of_its_sheet() {
    let (disk, clock) = (RamDisk::new(), clock());
    let world = World::on(&disk, &clock, true);
    let (observing, other) = world.act(|tx| {
        let (_, name) = named_cell(tx, 1, SCOPE, "kept")?;
        *world.held.lock().unwrap() = Some(name);
        // Resolve by name only. A retained point read would independently
        // refuse settlement once the rows no longer share a class.
        Ok((cell(tx, 1, SCOPE, 0)?, cell(tx, 1, SCOPE, 0)?))
    });
    assert_eq!(world.shown(observing, NAMED), 1, "resolved");
    let held = *world.held.lock().unwrap();
    world.home.close().unwrap();
    drop(world);
    let world = World::on(&disk, &clock, false);
    *world.held.lock().unwrap() = held;
    world.act(|tx| tx.put(other, VALUE, int(1)));
    assert_eq!(
        world.shown(observing, NAMED),
        -2,
        "a cell of the sheet is no longer disclosed with the observer"
    );
}
