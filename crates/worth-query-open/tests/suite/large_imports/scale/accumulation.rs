//! Independent row edges survive imports across several wide tables.
use std::collections::BTreeSet;
use worth_query_host::SnapshotRead;

use worth_query_decl::{
    worth_program, BranchAuthorization, EntityId, EntityRef, RebacPolicy, WorthBinaryValue,
    WorthEntity,
};
use worth_query_host::{Acted, Draft, Error, Home, Run, Session};
use worth_query_open::{RamDisk, RamMedia};

use crate::suite::fixture::{config, principal, EDITOR};
use crate::suite::one_job::{runs, AskOnce};

/// A table of rows wide enough to change many cells each.
macro_rules! panel {
    ($row:ident, $name:literal) => {
        #[derive(Clone, Copy, Default, WorthEntity)]
        #[worth(name = $name)]
        pub struct $row {
            pub a: i64,
            pub b: i64,
            pub c: i64,
            pub d: i64,
            pub e: i64,
            pub f: i64,
            pub g: i64,
            pub h: i64,
            pub i: i64,
            pub j: i64,
            pub k: i64,
            pub l: i64,
            pub m: i64,
            pub n: i64,
        }
    };
}

panel!(Wall, "ledger.wall");
panel!(Door, "ledger.door");
panel!(Roof, "ledger.roof");

/// One row, whose first cell is wanted.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "ledger.cell")]
#[repr(u8)]
pub enum First {
    Wall(EntityRef<Wall>) = 1,
    Door(EntityRef<Door>) = 2,
    Roof(EntityRef<Roof>) = 3,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "ledger.sum", question = First, output = u64, reads(Wall::A, Door::A, Roof::A), memo = none)]
pub struct Sum;

#[worth_query_host::action(name = "ledger.seed_rows", writes(Wall, Door, Roof))]
pub fn seed_rows(d: &mut Draft<'_, Ledger, SeedRows>) -> Result<Rows, Error> {
    let wall = d.insert(Wall::default())?;
    let door = d.insert(Door::default())?;
    let roof = d.insert(Roof::default())?;
    Ok(Rows {
        walls: [wall, wall],
        doors: [door, door],
        roofs: [roof, roof],
    })
}

#[worth_query_host::action(name = "ledger.import_walls", writes(Wall))]
pub fn import_walls(
    d: &mut Draft<'_, Ledger, ImportWalls>,
    count: u32,
) -> Result<EntityRef<Wall>, Error> {
    let first = d.insert(Wall::default())?;
    (1..count).try_fold(first, |_, _| d.insert(Wall::default()))
}

#[worth_query_host::action(name = "ledger.import_doors", writes(Door))]
pub fn import_doors(
    d: &mut Draft<'_, Ledger, ImportDoors>,
    count: u32,
) -> Result<EntityRef<Door>, Error> {
    let first = d.insert(Door::default())?;
    (1..count).try_fold(first, |_, _| d.insert(Door::default()))
}

#[worth_query_host::action(name = "ledger.import_roofs", writes(Roof))]
pub fn import_roofs(
    d: &mut Draft<'_, Ledger, ImportRoofs>,
    count: u32,
) -> Result<EntityRef<Roof>, Error> {
    let first = d.insert(Roof::default())?;
    (1..count).try_fold(first, |_, _| d.insert(Roof::default()))
}

#[worth_query_host::action(name = "ledger.set_roof_b", writes(Roof))]
pub fn set_roof_b(
    d: &mut Draft<'_, Ledger, SetRoofB>,
    first: EntityRef<Roof>,
    second: EntityRef<Roof>,
    value: i64,
) -> Result<(), Error> {
    d.set(first, Roof::B, value)?;
    d.set(second, Roof::B, value)
}

#[worth_query_host::action(name = "ledger.set_roof_a", writes(Roof))]
pub fn set_roof_a(
    d: &mut Draft<'_, Ledger, SetRoofA>,
    roof: EntityRef<Roof>,
    value: i64,
) -> Result<(), Error> {
    d.set(roof, Roof::A, value)
}

#[worth_query_host::action(name = "ledger.set_wall_a", writes(Wall))]
pub fn set_wall_a(
    d: &mut Draft<'_, Ledger, SetWallA>,
    wall: EntityRef<Wall>,
    value: i64,
) -> Result<(), Error> {
    d.set(wall, Wall::A, value)
}

worth_program! {
    pub struct Ledger;
    name: "ledger",


    declare: [
        Wall, Door, Roof,
        SeedRows, ImportWalls, ImportDoors, ImportRoofs, SetRoofB, SetRoofA, SetWallA,
        Sum
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn act<A>(s: &Session<Ledger>, input: A) -> A::Output
where
    Ledger: worth_query_decl::lowering::Declares<worth_query_decl::lowering::Action, A>,
    A: worth_query_host::InstalledAction<Ledger, Refusal = Error>
        + worth_query_decl::lowering::WorthAction<Basis = worth_query_decl::lowering::Latest>,
{
    s.act(Run::fresh(input))
        .and_then(Acted::executed)
        .unwrap()
        .0
}

pub struct Rows {
    walls: [EntityRef<Wall>; 2],
    doors: [EntityRef<Door>; 2],
    roofs: [EntityRef<Roof>; 2],
}

/// The rows whose recipe ran again on the head.
fn reran(home: &Home<Ledger>, s: &Session<Ledger>, rows: &Rows) -> BTreeSet<EntityId> {
    let pin = s.pin().unwrap();
    let walls = rows.walls.map(|id| (id.id(), First::Wall(id)));
    let doors = rows.doors.map(|id| (id.id(), First::Door(id)));
    let roofs = rows.roofs.map(|id| (id.id(), First::Roof(id)));
    let every = [walls, doors, roofs].into_iter().flatten();
    let ran = every.filter(|(_, first)| {
        let ask = || pin.once::<Sum>(first.clone()).unwrap();
        runs::<_, Sum, _>(home, &pin, ask).1 > 0
    });
    ran.map(|(id, _)| id).collect()
}

#[test]
fn an_import_that_fills_the_history_leaves_the_tables_it_never_wrote_warm() {
    let home =
        worth_query_open::HomeBuilder::<Ledger>::new(RamMedia::new(&RamDisk::new()), config());
    let home = home.bind_recipe::<Sum>(|c, first| {
        let cell = match first {
            First::Wall(id) => c.view(*id)?.a,
            First::Door(id) => c.view(*id)?.a,
            First::Roof(id) => c.view(*id)?.a,
        };
        Ok(u64::try_from(cell).unwrap())
    });
    let (home, _) = home.open().unwrap();
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    // One row of each table is older than its import, one part of it.
    let mut rows = act(&s, SeedRows {});
    assert_eq!(reran(&home, &s, &rows).len(), 3);
    // 16 cells a row, so 260,000 cells each: neither is too large for one
    // comparison, and both just fit the 524,288 the histories hold.
    rows.walls[1] = act(&s, ImportWalls { count: 16_250 });
    assert_eq!(reran(&home, &s, &rows), [rows.walls[1].id()].into());
    rows.doors[1] = act(&s, ImportDoors { count: 16_250 });
    assert_eq!(reran(&home, &s, &rows), [rows.doors[1].id()].into());

    // They leave no room, but a table that changed this little is granted it.
    rows.roofs[1] = act(&s, ImportRoofs { count: 400 });
    assert_eq!(reran(&home, &s, &rows), [rows.roofs[1].id()].into());

    // The next 80,000 are too many, and none of them is a wall or a door.
    act(&s, ImportRoofs { count: 5_000 });
    let roofs = rows.roofs.map(|id| id.id());
    assert!(
        reran(&home, &s, &rows).is_empty(),
        "all six row edges survive the import"
    );
    act(
        &s,
        SetRoofB {
            first: rows.roofs[0],
            second: rows.roofs[1],
            value: 1,
        },
    );
    assert_eq!(
        reran(&home, &s, &rows),
        roofs.into(),
        "only the two changed roofs rerun"
    );
    assert!(reran(&home, &s, &rows).is_empty());

    // Every table is still followed row by row.
    act(
        &s,
        SetRoofA {
            roof: rows.roofs[0],
            value: 1,
        },
    );
    assert_eq!(reran(&home, &s, &rows), [roofs[0]].into());
    act(
        &s,
        SetWallA {
            wall: rows.walls[1],
            value: 1,
        },
    );
    assert_eq!(reran(&home, &s, &rows), [rows.walls[1].id()].into());
}
