//! Only a reader of every witness sees the row. To everyone else each door
//! answers as in a world that never settled it.

use std::sync::Arc;

use worth_home::{ForkNote, LiveChange, MergeLanding};
use worth_relational::{DurabilityPolicy, Resolutions, RowDiff, WatchFootprint};

use super::*;
use crate::suite::fixture::{lifecycle, told};

/// Everything the reader is told, door by door.
#[derive(Debug, PartialEq)]
struct Seen {
    page: Vec<EntityId>,
    fields: Vec<Option<Vec<Value>>>,
    live: Vec<Vec<EntityId>>,
    lagged: u64,
    diff: Vec<RowDiff>,
    history: Vec<EntityId>,
    review: Option<worth_relational::Landing>,
}

/// The owners whose rows a reader of combination `bits` may read.
fn chosen(bits: usize) -> Vec<ScopeKey> {
    let held = OWNERS.iter().enumerate();
    held.filter(|(at, _)| bits & (1 << at) != 0)
        .map(|(_, scope)| *scope)
        .collect()
}

fn entities(changes: &[Arc<LiveChange>]) -> Vec<Vec<EntityId>> {
    let rows = |change: &Arc<LiveChange>| change.rows.iter().map(|row| row.entity()).collect();
    changes.iter().map(rows).collect()
}

fn seen(twin: bool, bits: usize) -> Seen {
    let world = apart(twin);
    world.admit(&chosen(bits));
    let before = world.view();
    let watch = world.home.subscribe(MAIN, READER).unwrap();
    let footprint = WatchFootprint::new().with(PAIR, GAP);
    watch.narrow(footprint).unwrap();
    world.act(|tx| meet(tx, world.parts, 7));
    let after = world.view();
    let page = after.entities(PAIR, None).unwrap();
    let values = |row: &EntityId| {
        let gap = after.get(*row, GAP).unwrap()?;
        Some(gap.field(0)?.value().cloned().into_iter().collect())
    };
    let fields = page.iter().map(values).collect();
    let diff = after.diff_from(&before).unwrap();
    let settled = after.commit();
    world.act(|tx| tx.remove(world.parts[0], MEETS));
    assert!(world.settled().is_empty());
    let past = world.home.view(MAIN, READER, Some(settled)).unwrap();
    let (changes, lagged) = told(&watch);
    Seen {
        page,
        fields,
        live: entities(&changes),
        lagged,
        diff,
        history: past.entities(PAIR, None).unwrap(),
        review: review(twin, bits).landed,
    }
}

/// What the reader is shown of a merge that settles the row.
fn review(twin: bool, bits: usize) -> MergeLanding {
    let world = apart(twin);
    world.admit(&chosen(bits));
    let source = (world.home)
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    world.act(|tx| lifecycle(tx, READER, source));
    let settle = |tx: &mut Tx| meet(tx, world.parts, 7);
    world.home.act(source, settle).unwrap();
    (world.home)
        .ref_transaction(MAIN, READER.into())
        .review_merge(source, &Resolutions::new(), READER, &Default::default())
        .unwrap()
        .0
}

#[test]
fn only_a_reader_of_every_witness_sees_the_row_through_any_door() {
    for bits in 0..8 {
        let (told, twin) = (seen(false, bits), seen(true, bits));
        assert!(twin.page.is_empty() && twin.live.is_empty());
        if bits != 7 {
            assert_eq!(told, twin, "witnesses {bits:03b}");
            continue;
        }
        let row = told.page[0];
        assert_eq!(told.page, [row]);
        assert_eq!(told.fields, [Some(vec![Value::UInt(7)])]);
        assert_eq!(told.live, [vec![row], vec![row]], "born, then retracted");
        assert_eq!(told.history, [row]);
        let of_row = |entities: Vec<EntityId>| entities.contains(&row);
        assert!(of_row(told.diff.iter().map(|d| d.entity).collect()));
        let landed = told.review.unwrap();
        assert!(landed.rows.iter().any(|row| row.entity.table() == PAIR));
    }
}
