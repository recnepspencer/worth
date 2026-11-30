//! Broadphase never loses an edge, and exact tests drop what it lets through.
use super::*;
use exact::{touches, Corners, Shape};
use worth_query_host::facade::ordered_index::WorthQuerySpatialBox3D;

/// A repeatable stream of edges and probes spread over a 100-unit cube.
struct Scatter(u64);
impl Scatter {
    fn unit(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 44) as f64 / f64::from(1 << 20)
    }

    fn corners(&mut self, extent: f64) -> Corners {
        let min = [(); 3].map(|()| (self.unit() * 100.0).floor());
        (min, min.map(|at| at + (self.unit() * extent).floor()))
    }
}

#[test]
fn a_universal_curved_edge_and_a_grazing_straight_edge_both_reach_the_exact_test() {
    let studio = Studio3D::new(vec![
        (1, [0.0; 3], [1.0, 1.0, 0.0]),
        (2, [50.0; 3], [60.0; 3]),
    ]);
    let session = studio.session();
    for edge in [
        add(3, [100.0, 0.0, 0.0], [101.0, 0.0, 0.0], Some(1.0)),
        add(4, [3.0, 1.0, 0.0], [3.0, 1.0, 0.0], Some(1.5)),
    ] {
        session.run(edge).unwrap();
    }
    studio.state.take_reached();

    // Edge 1 only touches the probe's corner, and it has no thickness in z.
    let found = session.query(find([1.0, 1.0, 0.0], [2.0; 3])).unwrap();
    let reached = studio.state.take_reached();
    assert!(
        [1, 3, 4].iter().all(|id| reached.contains(id)),
        "{reached:?}"
    );
    assert_eq!(ids(&found), [1, 4], "curve 3 is reached and then rejected");

    // The curves are counted beside the straight edges' hull, never inside it.
    let whole = session
        .index::<EdgeBoxes>()
        .root_summary(survey::everywhere())
        .unwrap()
        .into_summary();
    assert_eq!(
        whole,
        WorthQuerySpatialBox3D {
            universal_count: 2,
            ..WorthQuerySpatialBox3D::enclosing((
                [0.0; 3].map(CanonicalF64::from_f64),
                [60.0; 3].map(CanonicalF64::from_f64),
            ))
        }
    );
}

#[test]
fn scattered_probes_find_exactly_the_edges_an_exhaustive_scan_finds() {
    let mut scatter = Scatter(7);
    let mut shapes = Vec::new();
    let mut edges = Edges::new();
    for id in 1..=120 {
        let corners = scatter.corners(12.0);
        if id % 9 == 0 {
            shapes.push((id, corners, Some(scatter.unit() * 20.0)));
        } else {
            edges.push((id, corners.0, corners.1));
            shapes.push((id, corners, None));
        }
    }
    let studio = Studio3D::new(edges);
    let session = studio.session();
    for (id, corners, radius) in shapes.iter().filter(|(_, _, radius)| radius.is_some()) {
        session
            .run(add(*id, corners.0, corners.1, *radius))
            .unwrap();
    }
    let mut hits = 0;
    for _ in 0..40 {
        let region = scatter.corners(60.0);
        let expected: Vec<_> = shapes
            .iter()
            .filter(|(_, corners, radius)| {
                let shape = Shape {
                    corners: *corners,
                    radius: *radius,
                };
                touches(&shape, region)
            })
            .map(|(id, ..)| *id)
            .collect();
        hits += expected.len();
        let found = session.query(find(region.0, region.1)).unwrap();
        assert_eq!(ids(&found), expected, "{region:?}");
    }
    assert!(hits > 40, "the probes are not vacuous: {hits}");
}

#[test]
fn one_curved_edge_leaves_its_straight_siblings_prunable() {
    let edges = (1..=256)
        .map(|id| {
            let at = id as f64 * 10.0;
            (id, [at, 0.0, 0.0], [at + 1.0, 1.0, 0.0])
        })
        .collect();
    let studio = Studio3D::new(edges);
    let session = studio.session();
    session
        .run(add(
            400,
            [5_000.0, 0.0, 0.0],
            [5_001.0, 0.0, 0.0],
            Some(2.0),
        ))
        .unwrap();
    studio.state.take_reached();
    let found = session
        .query(find([1_280.0, 0.0, 0.0], [1_281.0, 1.0, 1.0]))
        .unwrap();
    assert_eq!(ids(&found), [128]);
    let reached = studio.state.take_reached();
    assert!(reached.contains(&400), "{reached:?}");
    assert!(reached.len() < 64, "{} of 257 edges reached", reached.len());
}

#[test]
fn a_stock_box_index_refines_its_matches_with_one_row_function() {
    let studio = Studio3D::new(vec![
        (1, [0.0; 3], [10.0; 3]),
        (2, [8.0, 0.0, 0.0], [9.0, 1.0, 1.0]),
    ]);
    let session = studio.session();
    let bounds = |min, max| {
        ids(&session
            .query(FindBounds {
                model: MODEL.to_owned(),
                region: WorthQueryBox3DF64::from_f64(min, max),
            })
            .unwrap())
    };
    let straight = |min, max| {
        ids(&session
            .query(FindStraight {
                model: MODEL.to_owned(),
                region: WorthQueryBox3DF64::from_f64(min, max),
            })
            .unwrap())
    };
    // The diagonal's box covers this corner; the diagonal itself does not.
    let corner = ([8.5, 0.0, 0.0], [9.0, 0.5, 0.5]);
    assert_eq!(bounds(corner.0, corner.1), [1, 2]);
    assert_eq!(straight(corner.0, corner.1), [2]);
    let middle = ([4.0; 3], [5.0; 3]);
    assert_eq!(bounds(middle.0, middle.1), [1]);
    assert_eq!(straight(middle.0, middle.1), [1]);
}
