//! Local reads track their own sheet. A live foreign target refuses
//! settlement, while scoped name resolution preserves its disclosure gate.

use worth_id::{EntityId, ScopeKey};
use worth_relational::{EntityName, Error, ProducerDefect, Tx, MAIN};
use worth_value::Value;

use super::co_disclosure_world::{
    cell, int, named_cell, observer, World, CELLS, HIDDEN, LOOSE_CLUSTER, NAMED, NEAR, PEEK,
    POINTS, SCANNED, SCANNER, SUM, TITLE, VALUE, WALKED,
};
use super::fixture::SCOPE;

#[test]
fn an_output_reads_its_sheet_and_its_sibling_cells_and_resolves_their_names() {
    let world = World::new();
    let (sibling, observing, sheet) = world.act(|tx| {
        let (sibling, name) = named_cell(tx, 1, SCOPE, "sibling")?;
        tx.put(sibling, VALUE, int(5))?;
        *world.held.lock().unwrap() = Some(name);
        let sheet = CELLS.owner_of(1);
        tx.put(sheet, TITLE, int(9))?;
        let observing = observer(tx, 1, sibling)?;
        tx.relate(NEAR, observing, sibling)?;
        Ok((sibling, observing, sheet))
    });
    assert_eq!(world.shown(observing, PEEK), 5);
    assert_eq!(
        world.shown(observing, NAMED),
        11,
        "resolved, and the sibling's name read"
    );
    assert_eq!(
        world.shown(observing, WALKED),
        2,
        "the walk entered the sibling"
    );

    world.act(|tx| tx.put(sibling, VALUE, int(6)));
    assert_eq!(
        world.shown(observing, PEEK),
        6,
        "the sibling's edit re-evaluated"
    );
    world.act(|tx| tx.put(observing, POINTS, vec![Value::Entity(sheet)]));
    assert_eq!(world.shown(observing, PEEK), 9, "a cell reads its sheet");
}

type Placed = Option<(EntityId, EntityName)>;

/// A genuine point miss, with either a withheld or never-born name.
fn twin(
    foreign: impl FnOnce(&mut Tx) -> Result<Placed, Error>,
    absent: EntityId,
    fallback: Option<EntityName>,
) -> (World, [i64; 3], Placed) {
    let world = World::new();
    let (observing, placed) = world.act(|tx| {
        let placed = foreign(tx)?;
        *world.held.lock().unwrap() = placed.map(|(_, name)| name).or(fallback);
        let observing = observer(tx, 1, absent)?;
        Ok((observing, placed))
    });
    if let Some((target, _)) = placed {
        let point = world.home.act(MAIN, |tx| {
            tx.put(observing, POINTS, vec![Value::Entity(target)])
        });
        let walk = world
            .home
            .act(MAIN, |tx| tx.relate(NEAR, observing, target));
        for refusal in [point, walk] {
            assert!(
                matches!(
                    refusal,
                    Err(Error::ProducerDefect {
                        defect: ProducerDefect::OutsideClass,
                        ..
                    })
                ),
                "{refusal:?}"
            );
        }
    }
    let shown = [PEEK, NAMED, WALKED].map(|aspect| world.shown(observing, aspect));
    (world, shown, placed)
}

/// Places a named cell of `value` on the sheet of `cluster` in `scope`.
fn foreign(
    cluster: u64,
    scope: ScopeKey,
    value: i64,
) -> impl FnOnce(&mut Tx) -> Result<Placed, Error> {
    move |tx| {
        let (entity, name) = named_cell(tx, cluster, scope, "foreign")?;
        tx.put(entity, VALUE, int(value))?;
        Ok(Some((entity, name)))
    }
}

#[test]
fn foreign_points_and_walks_refuse_without_distinguishing_a_withheld_name_from_a_missing_one() {
    let absent = EntityId::new(CELLS.child, 4_242, 0);
    let (seen, seen_shown, placed) = twin(foreign(2, SCOPE, 5), absent, None);
    let (_, hidden_shown, _) = twin(foreign(3, HIDDEN, 6), absent, None);
    // A world that never had the cell holds a name never born in it.
    let born_elsewhere = placed.map(|(_, name)| name);
    let (_, never_shown, _) = twin(|_| Ok(None), absent, born_elsewhere);
    assert_eq!(
        never_shown,
        [-1, -2, 1],
        "absent, a name never born, no edge"
    );
    assert_eq!(
        seen_shown, never_shown,
        "a cell of another sheet in the same scope"
    );
    assert_eq!(
        hidden_shown, never_shown,
        "a cell of another sheet in another scope"
    );

    let (foreign, _) = placed.expect("the seen world placed its foreign cell");
    let (_, edited) = seen
        .home
        .act(MAIN, |tx| tx.put(foreign, VALUE, int(50)))
        .expect("the foreign edit commits");
    assert_eq!(edited.derived().evaluated, 0, "{:?}", edited.derived());
}

#[test]
fn a_cluster_scan_reads_only_the_cluster_of_its_sheet() {
    let world = World::new();
    let (sheet, elsewhere) = world.act(|tx| {
        cell(tx, 1, SCOPE, 3)?;
        let elsewhere = cell(tx, 2, SCOPE, 40)?;
        let sheet = CELLS.owner_of(1);
        tx.put(sheet, SCANNED, int(1))?;
        Ok((sheet, elsewhere))
    });
    let refused = world.home.act(MAIN, |tx| tx.put(sheet, SCANNED, int(2)));
    assert!(matches!(
        refused,
        Err(Error::ProducerDefect {
            defect: ProducerDefect::OutsideClass,
            ..
        })
    ));
    assert_eq!(world.shown(sheet, SUM), 3);
    let (_, edited) = world
        .home
        .act(MAIN, |tx| tx.put(elsewhere, VALUE, int(41)))
        .unwrap();
    assert_eq!(edited.derived().evaluated, 0);
    assert_eq!(world.shown(sheet, SUM), 3, "its own cluster is summed");
}

#[test]
fn a_row_of_no_class_may_not_scan_a_cluster() {
    let world = World::new();
    let refused = world.home.act(MAIN, |tx| {
        tx.create(SCANNER, LOOSE_CLUSTER, SCOPE).map(drop)
    });
    assert!(
        matches!(refused, Err(Error::ProducerDefect { .. })),
        "{refused:?}"
    );
}

#[test]
fn observers_sharing_an_owner_track_only_targets_inside_their_class() {
    let world = World::new();
    let (sibling, foreign, visible, absent) = world.act(|tx| {
        let sibling = cell(tx, 1, SCOPE, 5)?;
        let foreign = cell(tx, 2, HIDDEN, 6)?;
        let visible = observer(tx, 1, sibling)?;
        let absent = observer(tx, 1, EntityId::new(CELLS.child, 4_242, 0))?;
        Ok((sibling, foreign, visible, absent))
    });
    let refused = world.home.act(MAIN, |tx| observer(tx, 1, foreign));
    assert!(matches!(
        refused,
        Err(Error::ProducerDefect {
            defect: ProducerDefect::OutsideClass,
            ..
        })
    ));
    let shown = || [visible, absent].map(|id| world.shown(id, PEEK));
    assert_eq!(shown(), [5, -1]);
    let (_, receipt) = world
        .home
        .act(MAIN, |tx| tx.put(foreign, VALUE, int(8)))
        .unwrap();
    assert_eq!(receipt.derived().evaluated, 0);
    world.act(|tx| tx.put(sibling, VALUE, int(9)));
    assert_eq!(shown(), [9, -1]);
}
