//! Independent row edges survive imports across several wide tables.
use crate::suite::one_job::DemandOnce;
use std::collections::BTreeSet;

use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthProducer,
    WorthSchema,
};
use worth_query_host::{
    Acted, Draft, EntityId, Error, Home, RamDisk, RamMedia, Reading, Run, Session,
};

use crate::suite::fixture::{config, principal, EDITOR};

/// A table of rows wide enough to change many cells each.
macro_rules! panel {
    ($row:ident, $name:literal) => {
        #[derive(Clone, Copy, Default, WorthSchema)]
        #[worth(entity = $name)]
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

#[derive(WorthProducer)]
#[worth(producer = "ledger.sum", evaluation = fresh, output = u64, reads(Wall::A, Door::A, Roof::A))]
pub struct Sum;

#[derive(WorthAction)]
#[worth(action = "ledger.edit", writes(Wall, Door, Roof))]
pub struct Edit {}

worth_program! {
    pub struct Ledger;
    name: "ledger",
    entities: [Wall, Door, Roof],
    actions: [Edit],
    producers: [Sum],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn edit<T>(
    s: &Session<Ledger>,
    f: impl FnMut(&mut Draft<'_, Ledger, Edit>) -> Result<T, Error>,
) -> T {
    (s.act::<Edit, _>(Run::Fresh, s.principal(), None, f))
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

/// The rows whose readings ran again on the head.
fn reran(s: &Session<Ledger>, rows: &Rows) -> BTreeSet<EntityId> {
    let mut ran = BTreeSet::new();
    let pin = s.pin().unwrap();
    macro_rules! read {
        ($table:ident) => {
            for id in rows.$table {
                let reading = [id.id()];
                pin.ask_once::<Sum>(Reading::for_rows(b"row", &reading), |c, _| {
                    ran.insert(id.id());
                    Ok(u64::try_from(c.view(id)?.a).unwrap())
                })
                .unwrap();
            }
        };
    }
    read!(walls);
    read!(doors);
    read!(roofs);
    ran
}

#[test]
fn an_import_that_fills_the_history_leaves_the_tables_it_never_wrote_warm() {
    let (home, _) = Home::<Ledger>::open(RamMedia::new(&RamDisk::new()), config()).unwrap();
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    // One row of each table is older than its import, one part of it.
    let mut rows = edit(&s, |d| {
        Ok(Rows {
            walls: [d.insert(Wall::default())?; 2],
            doors: [d.insert(Door::default())?; 2],
            roofs: [d.insert(Roof::default())?; 2],
        })
    });
    assert_eq!(reran(&s, &rows).len(), 3);
    // 16 cells a row, so 260,000 cells each: neither is too large for one
    // comparison, and both just fit the 524,288 the histories hold.
    rows.walls[1] = import!(&s, Wall, 16_250);
    assert_eq!(reran(&s, &rows), [rows.walls[1].id()].into());
    rows.doors[1] = import!(&s, Door, 16_250);
    assert_eq!(reran(&s, &rows), [rows.doors[1].id()].into());

    // They leave no room, but a table that changed this little is granted it.
    rows.roofs[1] = import!(&s, Roof, 400);
    assert_eq!(reran(&s, &rows), [rows.roofs[1].id()].into());

    // The next 80,000 are too many, and none of them is a wall or a door.
    import!(&s, Roof, 5_000);
    let roofs = rows.roofs.map(|id| id.id());
    assert!(
        reran(&s, &rows).is_empty(),
        "all six row edges survive the import"
    );
    edit(&s, |d| {
        for roof in rows.roofs {
            d.set(roof, Roof::B, 1)?;
        }
        Ok(())
    });
    assert_eq!(
        reran(&s, &rows),
        roofs.into(),
        "only the two changed roofs rerun"
    );
    assert!(reran(&s, &rows).is_empty());

    // Every table is still followed row by row.
    edit(&s, |d| d.set(rows.roofs[0], Roof::A, 1));
    assert_eq!(reran(&s, &rows), [roofs[0]].into());
    edit(&s, |d| d.set(rows.walls[1], Wall::A, 1));
    assert_eq!(reran(&s, &rows), [rows.walls[1].id()].into());
}
