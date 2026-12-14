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
