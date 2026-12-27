//! The hierarchical grid finds every overlapping box and prunes the rest.
use std::io::Write;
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

fn pruning(start: f64, spacing: f64, width: f64) {
    check_pruning(width, |i| [start + f64::from(i) * spacing; 3]);
}

fn check_pruning(width: f64, corner: impl Fn(i32) -> [f64; 3]) {
    let boxes: Vec<_> = (0..500)
        .map(|i| {
            // A collapsed Morton key must not get spatial order for free from IDs.
            let lo = corner(i * 137 % 500);
            (lo, lo.map(|x| x + width))
        })
        .collect();
    let mut index = SpatialIndex::new(HeapNodeStore::new());
    for (i, &(lo, hi)) in boxes.iter().enumerate() {
        index = index.insert(i, Aabb::quantize(lo, hi).unwrap()).unwrap();
    }
    let (lo, hi) = boxes[250];
    let mut hits = Vec::new();
    let mut raw = 0;
    let stats = index
        .query_with_stats(&Aabb::quantize(lo, hi).unwrap(), |&i, _| {
            raw += 1;
            let (a, b) = boxes[i];
            if (0..3).all(|axis| a[axis] <= hi[axis] && lo[axis] <= b[axis]) {
                hits.push(i);
            }
        })
        .unwrap();
    writeln!(
        std::io::stdout().lock(),
        "500 boxes probe={lo:?} width={width} {stats:?} raw={raw} exact={}",
        hits.len()
    )
    .unwrap();
    assert_eq!(hits, [250]);
    assert_eq!(stats.candidates, raw);
    assert!(raw <= 8);
    assert!(stats.leaf_entries < 100);
}

#[test]
fn normalized_boxes_prune_before_refinement() {
    pruning(-0.999, 0.004, 0.002);
}

#[test]
fn large_boxes_prune_before_refinement() {
    pruning(0., 20., 10.);
}

#[test]
fn micro_and_macro_coordinates_prune_before_refinement() {
    pruning(-0.05, 0.0002, 0.0001);
    pruning(0.000001, 0.000000004, 0.000000002);
    check_pruning(10_000., |i| {
        let x = -1_000_000. + f64::from(i % 100) * 20_000.;
        [x, f64::from(i / 100) * 20_000., x]
    });
}

#[test]
fn finite_closed_covers_never_lose_a_scan_hit() {
    let tiny = f64::from_bits(1);
    let intervals = [
        (-f64::MAX, f64::MAX),
        (-2000., -1000.),
        (-1., 1.),
        (-1., -tiny),
        (-tiny, -0.),
        (0., 0.),
        (tiny, tiny),
        (0., 1.),
        (1., 1.0001),
        (1000., 2000.),
        (2000., 12000.),
        (1e6, 1e6 + 1e4),
        (f64::MAX, f64::MAX),
    ];
    let boxes: Vec<_> = intervals
        .iter()
        .flat_map(|&(x, u)| {
            intervals
                .iter()
                .map(move |&(y, v)| ([x, y, -v], [u, v, -y]))
        })
        .collect();
    let mut index = SpatialIndex::new(HeapNodeStore::new());
    for (i, &(lo, hi)) in boxes.iter().enumerate() {
        let area = Aabb::quantize(lo, hi).unwrap();
        assert_eq!(Aabb::new(area.min(), area.max()), Ok(area));
        index = index.insert(i, area).unwrap();
    }
    for &(lo, hi) in &boxes {
        let mut candidates = vec![false; boxes.len()];
        index
            .query(&Aabb::quantize(lo, hi).unwrap(), |&i, _| {
                candidates[i] = true
            })
            .unwrap();
        for (i, &(a, b)) in boxes.iter().enumerate() {
            if (0..3).all(|d| a[d] <= hi[d] && lo[d] <= b[d]) {
                assert!(candidates[i], "missed {a:?}..{b:?} for {lo:?}..{hi:?}");
            }
        }
    }
}

#[test]
fn invalid_endpoints_are_refused_before_binning() {
    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(Aabb::quantize([x; 3], [1.; 3]).is_none());
        assert!(Aabb::quantize([0.; 3], [x; 3]).is_none());
    }
    assert!(Aabb::quantize([1.0_f64.next_up(); 3], [1.; 3]).is_none());
    let zero = Aabb::quantize([0.; 3], [0.; 3]).unwrap();
    assert!(Aabb::new([0; 3], zero.max()).is_err());
    assert_eq!(Some(zero), Aabb::quantize([-0.; 3], [-0.; 3]));
}

#[test]
fn binary64_bins_match_the_lean_vector() {
    fn vector(prefix: &str) -> Vec<i64> {
        include_str!("../../../../proofs/lean/relational/SpatialGrid.lean")
            .lines()
            .find_map(|line| line.strip_prefix(prefix))
            .unwrap()
            .trim_matches(['[', ']'])
            .split(", ")
            .map(|s| s.parse().unwrap())
            .collect()
    }
    let bins: Vec<_> = vector("def ranks : List Int := ")
        .into_iter()
        .map(|rank| {
            let x = f64::from_bits(rank.unsigned_abs());
            let x = if rank < 0 { -x } else { x };
            let point = Aabb::quantize([x; 3], [x; 3]).unwrap();
            assert_eq!(point.min(), point.max());
            point.min()[0]
        })
        .collect();
    assert_eq!(bins, vector("def bins : List Int := "));
}

#[test]
fn translated_points_keep_distinct_cells_and_prune_scrambled_identities() {
    use worth_ptree::SpatialEdit;
    let point = |i: u32| {
        let p = [
            65_536. + f64::from(i % 100) * 0.001,
            65_536. + f64::from(i / 100) * 0.001,
            0.,
        ];
        Aabb::quantize(p, p).unwrap()
    };
    let id = |i: u32| i * 3797 % 5000;
    let index = SpatialIndex::new(crate::paged_store::PageStore::default())
        .edit_batch((0..5000).map(|i| SpatialEdit::Put(id(i), point(i))))
        .unwrap();
    let index = SpatialIndex::from_tree(crate::reopened(index.tree()));
    let cells: std::collections::BTreeSet<_> = index
        .tree()
        .iter()
        .map(|entry| entry.unwrap().0.cell())
        .collect();
    let mut worst = 0;
    for i in (0..5000).step_by(71) {
        let mut hits = Vec::new();
        let stats = index
            .query_with_stats(&point(i), |&found, _| hits.push(found))
            .unwrap();
        assert_eq!(hits, [id(i)]);
        worst = worst.max(stats.leaf_entries);
    }
    assert_eq!(cells.len(), 5000);
    assert!(worst < 256, "worst leaf entries={worst}");
    let moved = index.remove(id(101), &point(101)).unwrap();
    assert_eq!(moved.len(), 4999);
    assert_eq!(
        moved
            .query_with_stats(&point(101), |_, _| {})
            .unwrap()
            .candidates,
        0
    );
}

#[test]
fn every_bin_bit_distinguishes_cells_at_each_grid_scale() {
    use worth_ptree::SpatialEdit;
    let base = [3_i64 << 50; 3];
    for width in [0, 2, 1 << 9, 1 << 17, 1 << 25] {
        let mut corners = vec![base];
        for axis in 0..3 {
            for bit in 0..53 {
                let mut corner = base;
                corner[axis] ^= 1 << bit;
                corners.push(corner);
            }
        }
        let edits = corners
            .iter()
            .enumerate()
            .map(|(id, &lo)| SpatialEdit::Put(id, aabb(lo, lo.map(|x| x + width))));
        let Ok(index) = SpatialIndex::new(HeapNodeStore::new()).edit_batch(edits);
        let cells: std::collections::BTreeSet<_> = index
            .tree()
            .iter()
            .map(|entry| entry.unwrap().0.cell())
            .collect();
        assert_eq!(cells.len(), corners.len(), "width {width}");
    }
}
