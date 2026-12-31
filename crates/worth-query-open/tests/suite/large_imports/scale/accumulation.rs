//! Independent row edges survive imports across several wide tables.
use std::collections::BTreeSet;
use worth_query_host::SnapshotRead;

use worth_query_decl::{
    worth_program, BranchAuthorization, EntityId, EntityRef, RebacPolicy, WorthAction,
    WorthBinaryValue, WorthEntity,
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
#[worth(name = "ledger.sum", question = First, output = u64, reads(Wall::A, Door::A, Roof::A))]
pub struct Sum;

#[derive(WorthAction)]
#[worth(name = "ledger.edit", writes(Wall, Door, Roof))]
pub struct Edit {}

worth_program! {
    pub struct Ledger;
    name: "ledger",
    entities: [Wall, Door, Roof],
    actions: [Edit],
    recipes: [Sum],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn edit<T>(
    s: &Session<Ledger>,
    mut f: impl FnMut(&mut Draft<'_, Ledger, Edit>) -> Result<T, Error>,
) -> T {
    (s.act(Run::fresh(s.principal(), Edit {}), |draft, _| f(draft)))
        .and_then(Acted::executed)
        .unwrap()
        .0
}

/// The last of `count` rows inserted by one commit.
macro_rules! import {
    ($s:expr, $row:ident, $count:expr) => {
        edit($s, |d| {
            let first = d.insert($row::default())?;
            (1..$count).try_fold(first, |_, _| d.insert($row::default()))
        })
    };
}

struct Rows {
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
    let mut rows = edit(&s, |d| {
        Ok(Rows {
            walls: [d.insert(Wall::default())?; 2],
            doors: [d.insert(Door::default())?; 2],
            roofs: [d.insert(Roof::default())?; 2],
        })
    });
    assert_eq!(reran(&home, &s, &rows).len(), 3);
    // 16 cells a row, so 260,000 cells each: neither is too large for one
    // comparison, and both just fit the 524,288 the histories hold.
    rows.walls[1] = import!(&s, Wall, 16_250);
    assert_eq!(reran(&home, &s, &rows), [rows.walls[1].id()].into());
    rows.doors[1] = import!(&s, Door, 16_250);
    assert_eq!(reran(&home, &s, &rows), [rows.doors[1].id()].into());

    // They leave no room, but a table that changed this little is granted it.
    rows.roofs[1] = import!(&s, Roof, 400);
    assert_eq!(reran(&home, &s, &rows), [rows.roofs[1].id()].into());

    // The next 80,000 are too many, and none of them is a wall or a door.
    import!(&s, Roof, 5_000);
    let roofs = rows.roofs.map(|id| id.id());
    assert!(
        reran(&home, &s, &rows).is_empty(),
        "all six row edges survive the import"
    );
    edit(&s, |d| {
        for roof in rows.roofs {
            d.set(roof, Roof::B, 1)?;
        }
        Ok(())
    });
    assert_eq!(
        reran(&home, &s, &rows),
        roofs.into(),
        "only the two changed roofs rerun"
    );
    assert!(reran(&home, &s, &rows).is_empty());

    // Every table is still followed row by row.
    edit(&s, |d| d.set(rows.roofs[0], Roof::A, 1));
    assert_eq!(reran(&home, &s, &rows), [roofs[0]].into());
    edit(&s, |d| d.set(rows.walls[1], Wall::A, 1));
    assert_eq!(reran(&home, &s, &rows), [rows.walls[1].id()].into());
}
