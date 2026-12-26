use std::sync::Arc;
use worth_id::{EntityId, TableId};
use worth_value::{
    decode_admitted, encode_column, footprint_edges, DecodeBudget, Error, Footprint,
    RankedFootprint,
};

#[test]
fn stored_images_round_trip_closed_extents_and_reject_malformed_coordinates() {
    for extent in [
        Footprint::All,
        Footprint::SpatialBoxes3D {
            scope: None,
            boxes: vec![],
        },
        Footprint::SpatialBoxes3D {
            scope: Some(u64::MAX),
            boxes: vec![([0.; 3], [1.; 3])],
        },
        Footprint::Keys(vec![0, u64::MAX]),
        Footprint::Interval {
            low: i64::MIN,
            high: i64::MAX,
        },
        Footprint::SpatialBox3D {
            scope: None,
            min: [-1., 0., 1.],
            max: [1., 0., 3.],
        },
    ] {
        let value = RankedFootprint::from(extent);
        let bytes = encode_column(&value).unwrap();
        assert_eq!(
            decode_admitted::<RankedFootprint>(bytes.as_bytes(), DecodeBudget::STORED).unwrap(),
            value
        );
    }
    // The first coordinate follows the fingerprint, extent tag and scope.
    let value = RankedFootprint::from(Footprint::SpatialBox3D {
        scope: None,
        min: [0.; 3],
        max: [1.; 3],
    });
    let mut bytes = encode_column(&value).unwrap().into_vec();
    for bad in [2., f64::NAN, f64::NEG_INFINITY] {
        bytes[10..18].copy_from_slice(&bad.to_bits().to_le_bytes());
        assert!(matches!(
            decode_admitted::<RankedFootprint>(&bytes, DecodeBudget::STORED),
            Err(Error::OutOfRange { .. })
        ));
    }
}

#[test]
fn persisted_point_checks_agree_with_pairwise_wave_edges() {
    let id = |n| EntityId::new(TableId::new(1), n, 0);
    let postings = [
        Footprint::All.into(),
        Footprint::Keys(vec![]).into(),
        Footprint::Keys(vec![3, 2, 3]).into(),
        Footprint::Keys(vec![2, 9]).into(),
        Footprint::Keys(vec![]).referencing([id(1)]),
        spatial(vec![]),
        spatial(vec![([-10.; 3], [-9.; 3]), ([0.; 3], [1.; 3])]),
        scoped(Some(1), vec![([0.; 3], [1.; 3])]),
        scoped(Some(2), vec![([0.; 3], [1.; 3])]),
        scoped(Some(2), vec![([5.; 3], [6.; 3])]),
        Footprint::SpatialBox3D {
            scope: Some(1),
            min: [0.5; 3],
            max: [2.; 3],
        }
        .into(),
        Footprint::Interval {
            low: i64::MIN,
            high: 0,
        }
        .into(),
        Footprint::Interval {
            low: 0,
            high: i64::MAX,
        }
        .into(),
        Footprint::SpatialBox3D {
            scope: None,
            min: [-1.; 3],
            max: [-0.; 3],
        }
        .into(),
        Footprint::SpatialBox3D {
            scope: None,
            min: [0.; 3],
            max: [1.; 3],
        }
        .into(),
        Footprint::SpatialBox3D {
            scope: None,
            min: [0., 0., 2.],
            max: [3.; 3],
        }
        .into(),
    ];
    for earlier in &postings {
        for later in &postings {
            let roots = [
                (0, (1, id(1)), vec![Arc::new(earlier.clone())]),
                (1, (2, id(2)), vec![Arc::new(later.clone())]),
            ];
            let mut covered = false;
            worth_value::footprint_edges(&roots, |a, b| {
                assert_eq!((a, b), (0, 1));
                covered = true;
                Ok::<_, ()>(())
            })
            .unwrap();
            assert_eq!(
                later.covers(id(1), earlier),
                covered,
                "{earlier:?} {later:?}"
            );
        }
    }
}

pub(super) fn scoped(scope: Option<u64>, boxes: Vec<([f64; 3], [f64; 3])>) -> RankedFootprint {
    Footprint::SpatialBoxes3D { scope, boxes }.into()
}

pub(super) fn spatial(boxes: Vec<([f64; 3], [f64; 3])>) -> RankedFootprint {
    scoped(None, boxes)
}

#[test]
fn box_sets_have_one_wire_order_and_reject_noncanonical_images() {
    let a = ([-2.; 3], [0.; 3]);
    let b = ([1.; 3], [2.; 3]);
    let image = spatial(vec![b, (a.0, [-0.; 3]), a]);
    let bytes = encode_column(&image).unwrap().into_vec();
    assert_eq!(image, spatial(vec![a, b]));
    assert_eq!(
        bytes,
        encode_column(&spatial(vec![a, b])).unwrap().into_vec()
    );
    assert_eq!(&bytes[8..14], &[4, 0, 2, 0, 0, 0]);
    let decode = |data: &[u8]| decode_admitted::<RankedFootprint>(data, DecodeBudget::STORED);
    assert_eq!(decode(&bytes).unwrap(), image);
    for bad in [-0., f64::NAN, f64::INFINITY, -3.] {
        let mut data = bytes.clone();
        data[38..46].copy_from_slice(&bad.to_bits().to_le_bytes());
        assert!(matches!(decode(&data), Err(Error::OutOfRange { .. })));
    }
    let mut data = bytes.clone();
    data[14..110].rotate_left(48);
    assert!(matches!(decode(&data), Err(Error::OutOfRange { .. })));
    data.copy_within(14..62, 62);
    assert!(matches!(decode(&data), Err(Error::OutOfRange { .. })));
    for bad in [3., f64::NEG_INFINITY, f64::NAN] {
        assert!(matches!(
            encode_column(&spatial(vec![a, ([1., 1., bad], b.1)])),
            Err(Error::OutOfRange { .. })
        ));
    }
}

#[test]
fn stored_box_count_is_bounded_and_spends_the_decode_budget() {
    let limit = Footprint::MAX_SPATIAL_BOXES;
    let image = spatial((0..limit).map(|i| ([i as f64; 3], [i as f64; 3])).collect());
    let mut bytes = encode_column(&image).unwrap().into_vec();
    let decode = |data: &[u8], items| {
        decode_admitted::<RankedFootprint>(data, DecodeBudget::new(65536, 64, items))
    };
    assert_eq!(decode(&bytes, limit as u64).unwrap(), image);
    assert!(matches!(
        decode(&bytes, limit as u64 - 1),
        Err(Error::OverBudget { what: "items", .. })
    ));
    bytes[10..14].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        decode(&bytes, u64::MAX),
        Err(Error::OutOfRange { .. })
    ));
}

pub(super) fn assert_overlap(reader: RankedFootprint, writer: RankedFootprint, expected: bool) {
    let id = |n| EntityId::new(TableId::new(1), n, 0);
    assert_eq!(reader.covers(id(1), &writer), expected);
    let roots = [
        (0, (1, id(1)), vec![Arc::new(writer)]),
        (1, (2, id(2)), vec![Arc::new(reader)]),
    ];
    let mut found = false;
    footprint_edges(&roots, |a, b| {
        assert_eq!((a, b), (0, 1));
        found = true;
        Ok::<_, ()>(())
    })
    .unwrap();
    assert_eq!(found, expected);
}

#[test]
fn lean_box_vectors_match_point_and_batch_coverage() {
    let source = include_str!("../../../../proofs/lean/relational/FootprintDag.lean");
    let rows = source
        .split_once("def boxVectors : List BoxCase := [")
        .unwrap()
        .1
        .split_once(']')
        .unwrap()
        .0;
    assert!(!rows.trim().is_empty());
    for row in rows.trim().lines() {
        let values: Vec<_> = row
            .trim()
            .trim_end_matches(',')
            .trim_matches(['(', ')'])
            .split(',')
            .map(|n| n.trim().parse::<i32>().unwrap())
            .collect();
        let [a, b, c, d, e, f, g, h, edge] = values[..] else {
            panic!("bad box vector")
        };
        let cube = |l, h| ([f64::from(l); 3], [f64::from(h); 3]);
        assert_overlap(
            spatial(vec![cube(a, b), cube(c, d)]),
            spatial(vec![cube(e, f), cube(g, h)]),
            edge == 1,
        );
    }
}

#[test]
fn perimeter_has_no_interior_edge_and_includes_the_second_zone() {
    let perimeter = spatial(vec![([-10.; 3], [-9.; 3]), ([9.; 3], [10.; 3])]);
    for (min, max, expected) in [
        ([0.; 3], [1.; 3], false),
        ([9.5; 3], [9.8; 3], true),
        ([9., 9., 11.], [10., 10., 12.], false),
    ] {
        assert_overlap(
            perimeter.clone(),
            Footprint::SpatialBox3D {
                scope: None,
                min,
                max,
            }
            .into(),
            expected,
        );
    }
}
