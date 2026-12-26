//! Scoped spatial unions and the coalescing of large ones.
use super::footprint::{assert_overlap, scoped, spatial};
use worth_value::{
    decode_admitted, encode_column, DecodeBudget, Error, Footprint, RankedFootprint,
};

type Region = ([f64; 3], [f64; 3]);

fn boxes(image: &RankedFootprint) -> &[Region] {
    let Footprint::SpatialBoxes3D { boxes, .. } = image.extent() else {
        panic!("not a box union: {image:?}")
    };
    boxes
}

fn within((min, max): Region, (low, high): Region) -> bool {
    (0..3).all(|k| low[k] <= min[k] && max[k] <= high[k])
}

/// 64 thin slots on each of two rims, at x in [-10, -9] and [9, 10].
fn rims() -> Vec<Region> {
    (0..128)
        .map(|i| {
            let side = if i % 2 == 0 { -10. } else { 9. };
            let y = f64::from(i / 2) * 0.5 - 16.;
            ([side, y, -1.], [side + 1., y + 0.25, 1.])
        })
        .collect()
}

#[test]
fn lean_scope_vectors_match_point_and_batch_coverage() {
    let source = include_str!("../../../../proofs/lean/relational/ScopedFootprint.lean");
    let rows = source
        .split_once("def scopeVectors : List ScopeCase := [")
        .unwrap()
        .1
        .split_once(']')
        .unwrap()
        .0;
    assert!(!rows.trim().is_empty());
    for row in rows.trim().lines() {
        let values: Vec<i128> = row
            .trim()
            .trim_end_matches(',')
            .trim_matches(['(', ')'])
            .split(',')
            .map(|n| n.trim().parse().unwrap())
            .collect();
        let [s, t, a, b, c, d, edge] = values[..] else {
            panic!("bad scope vector")
        };
        let scope = |n: i128| u64::try_from(n).ok();
        let cube = |l: i128, h: i128| ([l as f64; 3], [h as f64; 3]);
        let single = |n, (min, max)| {
            RankedFootprint::from(Footprint::SpatialBox3D {
                scope: scope(n),
                min,
                max,
            })
        };
        assert_overlap(
            scoped(scope(s), vec![cube(a, b)]),
            scoped(scope(t), vec![cube(c, d)]),
            edge == 1,
        );
        assert_overlap(single(s, cube(a, b)), single(t, cube(c, d)), edge == 1);
    }
}

#[test]
fn coalescing_covers_every_box_and_keeps_distant_rims_apart() {
    let input = rims();
    let image = scoped(Some(7), input.clone());
    let merged = boxes(&image);
    assert!(
        merged.len() <= Footprint::MAX_SPATIAL_BOXES,
        "{}",
        merged.len()
    );
    assert!(merged.len() >= 2);
    for &b in &input {
        assert!(merged.iter().any(|&c| within(b, c)), "{b:?} is uncovered");
    }
    assert!(matches!(
        image.extent(),
        Footprint::SpatialBoxes3D { scope: Some(7), .. }
    ));
    // No hull spans the empty centre, in this scope or unscoped.
    for scope in [Some(7), None] {
        assert_overlap(
            image.clone(),
            scoped(scope, vec![([0.; 3], [1.; 3])]),
            false,
        );
        assert_overlap(
            image.clone(),
            scoped(scope, vec![([9.5, 0., 0.], [9.6, 0.1, 0.1])]),
            true,
        );
    }
    assert_overlap(
        image.clone(),
        scoped(Some(8), vec![([9.5, 0., 0.], [9.6, 0.1, 0.1])]),
        false,
    );
    let bytes = encode_column(&image).unwrap();
    assert_eq!(
        decode_admitted::<RankedFootprint>(bytes.as_bytes(), DecodeBudget::STORED).unwrap(),
        image
    );
}

#[test]
fn coalescing_depends_only_on_the_set_of_boxes() {
    let input = rims();
    let expected = spatial(input.clone());
    let mut shuffled: Vec<_> = input.iter().rev().copied().collect();
    shuffled.rotate_left(37);
    shuffled.extend_from_slice(&input[..9]);
    // Signed zero names the same coordinate.
    shuffled.push(([-10., -0., -1.], [-9., 0.25, 1.]));
    assert_eq!(spatial(shuffled), expected);
}

#[test]
fn coalescing_merges_the_nearest_pair_first() {
    // 64 unit cubes three apart, plus one that overlaps the first.
    let cube = |x: f64| ([x, 0., 0.], [x + 1., 1., 1.]);
    let mut input: Vec<_> = (0..64).map(|i| cube(f64::from(i) * 3.)).collect();
    input.push(([0.5, 0., 0.], [1.5, 1., 1.]));
    let mut expected: Vec<_> = (1..64).map(|i| cube(f64::from(i) * 3.)).collect();
    expected.insert(0, ([0., 0., 0.], [1.5, 1., 1.]));
    assert_eq!(boxes(&spatial(input)), expected.as_slice());
}

#[test]
fn an_invalid_box_is_refused_by_name_before_the_box_count() {
    let mut input = rims();
    input.push(([0., f64::NAN, 0.], [1.; 3]));
    assert!(matches!(
        encode_column(&spatial(input)),
        Err(Error::OutOfRange {
            what: "invalid spatial footprint"
        })
    ));
}

#[test]
fn a_contained_box_merges_before_separate_small_neighbours() {
    // Merging the contained box costs no new space; joining two cubes
    // spans an empty gap even though their hull is smaller.
    let cube = |x: f64| ([x, 0., 0.], [x + 1., 1., 1.]);
    let wide = ([200., 0., 0.], [300., 1., 1.]);
    let mut input: Vec<_> = (0..63).map(|i| cube(f64::from(i) * 3.)).collect();
    let mut expected = input.clone();
    expected.push(wide);
    input.extend([wide, cube(250.)]);
    assert_eq!(boxes(&spatial(input)), expected.as_slice());
}
