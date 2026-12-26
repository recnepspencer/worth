//! Regions of a toy law, closed spans on numbered floors, are found by the
//! changes that enter, leave or stay inside them, as a full scan finds them.
use std::collections::BTreeMap;
use worth_ptree::{Crossing, RegionEdit, RegionIndex, RegionLaw};

use crate::Seed;

#[derive(Clone, Debug, Eq, PartialEq)]
struct Span {
    floor: u64,
    low: i64,
    high: i64,
}

type At = (u64, i64);

/// Floors and points some span below reaches.
#[derive(Clone, Debug)]
struct Reach {
    floors: (u64, u64),
    points: (i64, i64),
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Spans;

impl RegionLaw for Spans {
    type Place = At;
    type Region = Span;
    type Image = At;
    type Cover = Reach;

    fn place(region: &Span) -> At {
        (region.floor, region.low)
    }

    fn cover(region: &Span) -> Reach {
        Reach {
            floors: (region.floor, region.floor),
            points: (region.low, region.high),
        }
    }

    fn join(a: &Reach, b: &Reach) -> Reach {
        Reach {
            floors: (a.floors.0.min(b.floors.0), a.floors.1.max(b.floors.1)),
            points: (a.points.0.min(b.points.0), a.points.1.max(b.points.1)),
        }
    }

    fn may_enter((floor, at): &At, cover: &Reach) -> bool {
        (cover.floors.0..=cover.floors.1).contains(floor)
            && (cover.points.0..=cover.points.1).contains(at)
    }

    fn holds((floor, at): &At, region: &Span) -> bool {
        *floor == region.floor && (region.low..=region.high).contains(at)
    }

    fn crosses(before: Option<&At>, after: Option<&At>, region: &Span) -> bool {
        let inside = |image: Option<&At>| image.is_some_and(|at| Self::holds(at, region));
        inside(before) != inside(after)
    }
}

type Index = RegionIndex<Spans, u32>;

fn index() -> Index {
    RegionIndex::new(worth_ptree::HeapNodeStore::new())
}

fn edited(index: &Index, edits: Vec<RegionEdit<Spans, u32>>) -> Index {
    let Ok(next) = index.edit_batch(edits);
    next
}

fn change(before: Option<At>, after: Option<At>) -> Crossing<Spans> {
    Crossing { before, after }
}

/// Who `change` crosses and who it touches, in index order, with repeats.
fn asked(index: &Index, change: &Crossing<Spans>) -> (Vec<u32>, Vec<u32>) {
    let (mut crossed, mut touched) = (Vec::new(), Vec::new());
    let Ok(_) = index.crossed(change, |id, _| crossed.push(*id));
    let Ok(_) = index.touched(change, |id, _| touched.push(*id));
    crossed.sort_unstable();
    touched.sort_unstable();
    (crossed, touched)
}

#[test]
fn random_changes_find_the_regions_a_full_scan_finds() {
    for start in 1..=8_u64 {
        let mut seed = Seed(start * 0x9e37_79b9);
        let mut held: BTreeMap<u32, Span> = BTreeMap::new();
        let mut index = index();
        for step in 0..60 {
            let edits = (0..1 + seed.below(24)).map(|_| {
                let id = seed.below(150) as u32;
                match held.remove(&id) {
                    Some(old) => RegionEdit::Remove(id, old),
                    None => {
                        let low = seed.below(90) as i64;
                        let span = Span {
                            floor: seed.below(4),
                            low,
                            high: low + seed.below(12) as i64,
                        };
                        held.insert(id, span.clone());
                        RegionEdit::Put(id, span)
                    }
                }
            });
            let edits = edits.collect();
            index = edited(&index, edits);
            assert_eq!(index.len(), held.len());
            for _ in 0..12 {
                let mut image =
                    || (seed.below(5) > 0).then(|| (seed.below(4), seed.below(105) as i64));
                let before = image();
                // Some changes leave the row where it was.
                let after = if image().is_some_and(|(floor, _)| floor == 0) {
                    before
                } else {
                    image()
                };
                let change = change(before, after);
                let scan = |exact: &dyn Fn(&Span) -> bool| -> Vec<u32> {
                    let found = held.iter().filter(|(_, span)| exact(span));
                    found.map(|(id, _)| *id).collect()
                };
                let expected = (
                    scan(&|span| {
                        let inside = |at: Option<At>| {
                            at.is_some_and(|at| {
                                at.0 == span.floor && span.low <= at.1 && at.1 <= span.high
                            })
                        };
                        inside(before) != inside(after)
                    }),
                    scan(&|span| {
                        before
                            .iter()
                            .chain(&after)
                            .any(|at| at.0 == span.floor && span.low <= at.1 && at.1 <= span.high)
                    }),
                );
                assert_eq!(
                    asked(&index, &change),
                    expected,
                    "seed {start}, step {step}: {change:?}"
                );
            }
        }
    }
}

#[test]
fn a_row_moving_inside_one_region_touches_it_and_crosses_nothing() {
    let span = Span {
        floor: 1,
        low: 10,
        high: 20,
    };
    let index = edited(&index(), vec![RegionEdit::Put(7, span)]);
    let at = |point| Some((1, point));
    assert_eq!(asked(&index, &change(at(10), at(20))), (vec![], vec![7]));
    assert_eq!(asked(&index, &change(at(15), at(15))), (vec![], vec![7]));
    assert_eq!(asked(&index, &change(at(20), at(21))), (vec![7], vec![7]));
    assert_eq!(asked(&index, &change(None, at(10))), (vec![7], vec![7]));
    assert_eq!(
        asked(&index, &change(at(9), Some((2, 15)))),
        (vec![], vec![])
    );
}

#[test]
fn the_last_edit_of_an_identity_at_a_place_wins() {
    let narrow = Span {
        floor: 0,
        low: 5,
        high: 6,
    };
    let wide = Span {
        high: 50,
        ..narrow.clone()
    };
    let put = |span: &Span| RegionEdit::Put(3, span.clone());
    let base = edited(&index(), vec![put(&narrow), put(&wide)]);
    assert_eq!(asked(&base, &change(None, Some((0, 40)))).0, [3]);
    let gone = edited(&base, vec![put(&narrow), RegionEdit::Remove(3, narrow)]);
    assert!(gone.is_empty());
    assert_eq!(base.len(), 1, "a retained version keeps its regions");
}

#[test]
fn one_change_enters_a_few_nodes_among_many_floors() {
    let spans = (0..5_000_u32).map(|id| {
        let span = Span {
            floor: u64::from(id),
            low: 0,
            high: 10,
        };
        RegionEdit::Put(id, span)
    });
    let index = edited(&index(), spans.collect());
    let mut found = Vec::new();
    let moved = change(Some((40, 5)), Some((4_000, 5)));
    let Ok(entered) = index.crossed(&moved, |id, _| found.push(*id));
    assert_eq!(found, [40, 4_000]);
    let Ok(height) = index.tree().height();
    assert!(
        entered <= 2 * height,
        "two paths of {height} entered {entered}"
    );
    let Ok(outside) = index.crossed(&change(None, Some((40, 11))), |_, _| ());
    assert_eq!(outside, 0, "a point past every span enters nothing");
}
