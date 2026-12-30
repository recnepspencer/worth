//! What a derived output may read beyond its own row: the rows disclosed
//! with it, its owner and its sibling cells, by value and by name. A row of
//! another owner, in its scope or another, reads exactly as one that never
//! existed, so twin worlds differing only in such a row produce identical
//! outputs, and editing it evaluates nothing. A cluster scan reads only the
//! subject's own cluster.

use worth_id::{EntityId, ScopeKey};
use worth_relational::{EntityName, Error, Tx, MAIN};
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

/// A world whose observer, on sheet 1, points at, holds the name of and
/// walks to the cell `foreign` places, or else points at `absent` and
/// holds `fallback`; answers the world, the observer's `PEEK`, `NAMED` and
/// `WALKED`, and what was placed.
fn twin(
    foreign: impl FnOnce(&mut Tx) -> Result<Placed, Error>,
    absent: EntityId,
    fallback: Option<EntityName>,
) -> (World, [i64; 3], Placed) {
    let world = World::new();
    let (observing, placed) = world.act(|tx| {
        let placed = foreign(tx)?;
        *world.held.lock().unwrap() = placed.map(|(_, name)| name).or(fallback);
        let target = placed.map_or(absent, |(entity, _)| entity);
        let observing = observer(tx, 1, target)?;
        if let Some((entity, _)) = placed {
            tx.relate(NEAR, observing, entity)?;
        }
        Ok((observing, placed))
    });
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
fn a_cell_of_another_sheet_in_any_scope_reads_exactly_as_one_that_never_existed() {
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
        tx.put(sheet, SCANNED, int(2))?;
        Ok((sheet, elsewhere))
    });
    assert_eq!(
        world.shown(sheet, SUM),
        0,
        "another sheet's cluster reads as empty"
    );
    let (_, edited) = world
        .home
        .act(MAIN, |tx| tx.put(elsewhere, VALUE, int(41)))
        .unwrap();
    assert_eq!(edited.derived().evaluated, 0);
    world.act(|tx| tx.put(sheet, SCANNED, int(1)));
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
    let (sibling, foreign, visible, hidden, absent) = world.act(|tx| {
        let sibling = cell(tx, 1, SCOPE, 5)?;
        let foreign = cell(tx, 2, HIDDEN, 6)?;
        let visible = observer(tx, 1, sibling)?;
        let hidden = observer(tx, 1, foreign)?;
        let absent = observer(tx, 1, EntityId::new(CELLS.child, 4_242, 0))?;
        Ok((sibling, foreign, visible, hidden, absent))
    });
    let shown = || [visible, hidden, absent].map(|id| world.shown(id, PEEK));
    assert_eq!(shown(), [5, -1, -1]);
    let (_, receipt) = world
        .home
        .act(MAIN, |tx| tx.put(foreign, VALUE, int(8)))
        .unwrap();
    assert_eq!(receipt.derived().evaluated, 0);
    world.act(|tx| tx.put(sibling, VALUE, int(9)));
    assert_eq!(shown(), [9, -1, -1]);
}
