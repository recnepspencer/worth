//! The spatial, interval and posting indexes answer like a scan across a
//! flush, a reopen from the root handle alone, and edits of the reopened
//! index.
use std::collections::{BTreeMap, BTreeSet};

use worth_ptree::{Aabb, Interval, IntervalIndex, Postings, SpatialIndex};

use crate::paged_store::PageStore;
use crate::tree_shape::assert_shape;
use crate::{reopened, Seed};

fn aabb(min: [i64; 3], max: [i64; 3]) -> Aabb {
    Aabb::new(min, max).unwrap()
}

#[test]
fn a_reopened_spatial_index_finds_every_overlap_after_edits() {
    let mut index = SpatialIndex::new(PageStore::default());
    let mut boxes = BTreeMap::new();
    let mut seed = Seed(0x5a7a);
    let face = aabb([-500_000, -500_000, 0], [500_000, 500_000, 10]);
    let pile = aabb([7_000, 7_000, 7_000], [7_010, 7_010, 7_010]);
    for id in 0..2_400u32 {
        let corner = [0, 1, 2].map(|_| seed.below(200_000) as i64);
        let shape = match id {
            0 => face,
            id if id % 3 == 0 => pile,
            _ => aabb(corner, corner.map(|at| at + 1 + seed.below(60) as i64)),
        };
        index = index.insert(id, shape).expect("insert");
        boxes.insert(id, shape);
    }
    let check = |index: &SpatialIndex<u32, PageStore<_, _, _>>, boxes: &BTreeMap<u32, Aabb>| {
        let mut seed = Seed(0x9e7);
        let probes = (0..40).map(|_| {
            let corner = [0, 1, 2].map(|_| seed.below(200_000) as i64);
            aabb(corner, corner.map(|at| at + seed.below(9_000) as i64))
        });
        for query in probes.chain([pile, face]) {
            let mut found = Vec::new();
            index.query(&query, |id, _| found.push(*id)).expect("query");
            found.sort_unstable();
            let expected: Vec<u32> = boxes
                .iter()
                .filter(|(_, at)| at.intersects(&query))
                .map(|(id, _)| *id)
                .collect();
            assert_eq!(found, expected, "{query:?}");
        }
    };
    let mut index = SpatialIndex::from_tree(reopened(index.tree()));
    check(&index, &boxes);
    for id in (0..2_400u32).filter(|id| id % 5 == 0) {
        index = index.remove(id, &boxes[&id]).expect("remove");
        boxes.remove(&id);
    }
    index = index.insert(9_999, pile).expect("insert");
    boxes.insert(9_999, pile);
    check(&index, &boxes);
    let index = SpatialIndex::from_tree(reopened(index.tree()));
    check(&index, &boxes);
    assert_eq!(index.len(), boxes.len());
    assert_shape(index.tree());
}

#[test]
fn a_reopened_interval_index_stabs_like_a_scan_after_edits() {
    let mut index = IntervalIndex::new(PageStore::default());
    let mut intervals = BTreeMap::new();
    let mut seed = Seed(0x1a7e);
    for id in 0..3_000u32 {
        let lower = seed.below(100_000) as i64;
        let upper = lower + seed.below(if id % 100 == 0 { 50_000 } else { 200 }) as i64;
        index = index
            .insert(id, Interval::new(lower, upper).unwrap())
            .expect("insert");
        intervals.insert(id, (lower, upper));
    }
    let mut index = IntervalIndex::from_tree(reopened(index.tree()));
    for id in (0..3_000u32).filter(|id| id % 3 == 0) {
        index = index.remove(id, intervals[&id].0).expect("remove");
        intervals.remove(&id);
    }
    let index = IntervalIndex::from_tree(reopened(index.tree()));
    for _ in 0..150 {
        let point = seed.below(160_000) as i64;
        let mut found = Vec::new();
        index
            .stab(&point, |id, _, _| found.push(*id))
            .expect("stab");
        found.sort_unstable();
        let expected: Vec<u32> = intervals
            .iter()
            .filter(|(_, (lower, upper))| *lower <= point && point <= *upper)
            .map(|(id, _)| *id)
            .collect();
        assert_eq!(found, expected, "point {point}");
    }
    assert_eq!(
        index.stab(&1_000_000, |_, _, _| {}).expect("stab"),
        0,
        "past every interval"
    );
    assert_shape(index.tree());
}

#[test]
fn reopened_postings_count_and_list_each_terms_documents_after_edits() {
    let mut postings = Postings::new(PageStore::default());
    let mut oracle: BTreeMap<u64, BTreeSet<u64>> = BTreeMap::new();
    let mut seed = Seed(0x9057);
    for document in 0..1_200 {
        let terms: Vec<u64> = (0..1 + seed.below(6)).map(|_| seed.below(50)).collect();
        terms.iter().for_each(|term| {
            oracle.entry(*term).or_default().insert(document);
        });
        postings = postings.add(document, terms).expect("add");
    }
    let mut postings = Postings::from_tree(reopened(postings.tree()));
    for document in (0..1_200).step_by(7) {
        postings = postings.remove(document, 0..50).expect("remove");
        oracle.values_mut().for_each(|documents| {
            documents.remove(&document);
        });
    }
    let postings = Postings::from_tree(reopened(postings.tree()));
    for term in 0..51 {
        let expected = oracle.get(&term).cloned().unwrap_or_default();
        assert_eq!(
            postings.document_frequency(&term),
            Ok(expected.len() as u64),
            "term {term}"
        );
        assert!(
            postings
                .documents(&term)
                .expect("documents")
                .iter()
                .eq(expected.iter()),
            "term {term}"
        );
    }
    assert_shape(postings.tree());
}

#[test]
fn batched_moves_keep_the_last_bounds_and_exact_summaries_after_reopen() {
    use worth_ptree::{BoxSummary, Edit, IntervalEdit, IntervalSummary, SpatialEdit};

    let intervals = IntervalIndex::new(PageStore::default())
        .edit_batch([
            IntervalEdit::Put(1u32, Interval::new(0i64, 100).unwrap()),
            IntervalEdit::Remove(1, 0),
            IntervalEdit::Put(1, Interval::new(5, 6).unwrap()),
            IntervalEdit::Remove(1, 5),
            IntervalEdit::Put(1, Interval::new(5, 20).unwrap()),
            IntervalEdit::Put(2, Interval::new(-1, 50).unwrap()),
            IntervalEdit::Remove(2, -1),
        ])
        .unwrap();
    let intervals = IntervalIndex::from_tree(reopened(intervals.tree()));
    assert_eq!(
        intervals.tree().summary(),
        IntervalSummary::new(1, Some(5), Some(20))
    );
    let mut hits = Vec::new();
    intervals.stab(&20, |id, _, _| hits.push(*id)).unwrap();
    assert_eq!(hits, [1]);

    let far = aabb([4096; 3], [8192; 3]);
    let first = aabb([0; 3], [5; 3]);
    let last = aabb([8; 3], [15; 3]);
    let boxes = SpatialIndex::new(PageStore::default())
        .edit_batch([
            SpatialEdit::Put(1u32, far),
            SpatialEdit::Remove(1, far),
            SpatialEdit::Put(1, first),
            SpatialEdit::Remove(1, first),
            SpatialEdit::Put(1, last),
            SpatialEdit::Put(2, far),
            SpatialEdit::Remove(2, far),
        ])
        .unwrap();
    let boxes = SpatialIndex::from_tree(reopened(boxes.tree()));
    assert_eq!(boxes.tree().summary(), BoxSummary::new(1, Some(last)));
    hits.clear();
    boxes.query(&last, |id, _| hits.push(*id)).unwrap();
    assert_eq!(hits, [1]);

    let postings = Postings::new(PageStore::default())
        .edit_batch([
            Edit::Put((3u64, 9), ()),
            Edit::Put((3, 12), ()),
            Edit::Remove((3, 9)),
            Edit::Remove((3, 12)),
            Edit::Put((3, 9), ()),
        ])
        .unwrap();
    let postings = Postings::from_tree(reopened(postings.tree()));
    assert_eq!(postings.documents(&3).unwrap(), [9]);
    assert_eq!(postings.document_frequency(&3).unwrap(), 1);
}
