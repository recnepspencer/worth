use worth_value::{
    decode_admitted, encode_column, DecodeBudget, Error, Footprint, RankedFootprint,
};

#[test]
fn stored_images_round_trip_closed_extents_and_reject_malformed_coordinates() {
    for extent in [
        Footprint::All,
        Footprint::Keys(vec![0, u64::MAX]),
        Footprint::Interval {
            low: i64::MIN,
            high: i64::MAX,
        },
        Footprint::SpatialBox3D {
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
    // The first coordinate follows the fingerprint and extent tag.
    let value = RankedFootprint::from(Footprint::SpatialBox3D {
        min: [0.; 3],
        max: [1.; 3],
    });
    let mut bytes = encode_column(&value).unwrap().into_vec();
    for bad in [2., f64::NAN, f64::NEG_INFINITY] {
        bytes[9..17].copy_from_slice(&bad.to_bits().to_le_bytes());
        assert!(matches!(
            decode_admitted::<RankedFootprint>(&bytes, DecodeBudget::STORED),
            Err(Error::OutOfRange { .. })
        ));
    }
}

#[test]
fn persisted_point_checks_agree_with_pairwise_wave_edges() {
    use std::sync::Arc;
    use worth_id::{EntityId, TableId};
    let id = |n| EntityId::new(TableId::new(1), n, 0);
    let postings = [
        Footprint::All.into(),
        Footprint::Keys(vec![]).into(),
        Footprint::Keys(vec![3, 2, 3]).into(),
        Footprint::Keys(vec![2, 9]).into(),
        Footprint::Keys(vec![]).referencing([id(1)]),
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
            min: [-1.; 3],
            max: [-0.; 3],
        }
        .into(),
        Footprint::SpatialBox3D {
            min: [0.; 3],
            max: [1.; 3],
        }
        .into(),
        Footprint::SpatialBox3D {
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
