//! The hierarchical grid finds every overlapping box and prunes the rest.
use worth_ptree::{Aabb, Error, HeapNodeStore, SpatialIndex};

use crate::Seed;

fn aabb(min: [i64; 3], max: [i64; 3]) -> Aabb {
    Aabb::new(min, max).unwrap()
}

#[test]
fn a_giant_face_beside_tiny_fillets_answers_like_a_scan() {
    let mut index = SpatialIndex::new(HeapNodeStore::new());
    let mut boxes = Vec::new();
    let face = aabb([-500_000, -500_000, 0], [500_000, 500_000, 10]);
    let Ok(placed) = index.insert(0u32, face);
    index = placed;
    boxes.push((0u32, face));
    let mut seed = Seed(0xf111e7);
    for id in 1..=2_000u32 {
        let corner = [0, 1, 2].map(|_| 100_000 + seed.below(20_000) as i64);
        let fillet = aabb(corner, corner.map(|at| at + 1 + seed.below(40) as i64));
        let Ok(placed) = index.insert(id, fillet);
        index = placed;
        boxes.push((id, fillet));
    }
    let queries = [
        aabb([-400_000, -400_000, 0], [-399_000, -399_000, 5]),
        aabb([100_000, 100_000, 100_000], [102_000, 102_000, 102_000]),
        aabb([0, 0, 0], [130_000, 130_000, 130_000]),
        aabb([600_000, 600_000, 600_000], [600_001, 600_001, 600_001]),
    ];
    let mut visits = Vec::new();
    for query in &queries {
        let mut found = Vec::new();
        let Ok(entered) = index.query(query, |id, _| found.push(*id));
        visits.push(entered);
        found.sort_unstable();
        let expected: Vec<u32> = boxes
            .iter()
            .filter(|(_, aabb)| aabb.intersects(query))
            .map(|(id, _)| *id)
            .collect();
        assert_eq!(found, expected, "{query:?}");
    }
    let Ok(height) = index.tree().height();
    assert!(
        visits[0] <= 2 * height,
        "a query on the face alone visits {}",
        visits[0]
    );
    assert_eq!(visits[3], 0, "a query outside everything enters nothing");
    assert_eq!(index.tree().summary().count(), 2_001);
}

#[test]
fn removing_a_box_needs_its_identity_and_box() {
    let small = aabb([0, 0, 0], [3, 3, 3]);
    let Ok(index) = SpatialIndex::new(HeapNodeStore::new()).insert("a", small);
    let Ok(index) = index.insert("b", aabb([0, 0, 0], [3_000, 3_000, 3_000]));
    let Ok(index) = index.remove("a", &small);
    let mut found = Vec::new();
    let Ok(_entered) = index.query(&small, |id, _| found.push(*id));
    assert_eq!((found, index.len()), (vec!["b"], 1));
}

#[test]
fn boxes_outside_the_grid_or_inverted_are_refused() {
    assert_eq!(
        Aabb::new([0, 0, 0], [1 << 30, 0, 0]),
        Err(Error::CoordinateOutOfRange {
            coordinate: 1 << 30
        })
    );
    assert_eq!(Aabb::new([5, 0, 0], [4, 0, 0]), Err(Error::InvertedBox));
}
