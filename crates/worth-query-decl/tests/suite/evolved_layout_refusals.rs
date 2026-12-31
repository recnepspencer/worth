//! What an evolved decode refuses: a layout whose historical field changed
//! type, a future layout, every truncation, bytes a frame or a column does
//! not account for, every corrupted frame length or wire tag, and work past
//! the decode budget. None of them is ever read as an earlier layout.

use proptest::prelude::*;
use worth_query_decl::lowering::{decode_admitted, encode_column, DecodeBudget, ValueError};
use worth_query_decl::{lowering::decode_evolved, WorthBinaryValue};

use super::evolved_layouts::{calibrated, reading, station_v2, v2, v3};

mod retyped {
    use worth_query_decl::WorthBinaryValue;

    /// Version 2 as a build that gave `humidity` another type wrote it.
    #[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
    #[worth(name = "acme.reading", version = 2)]
    pub struct Reading {
        pub celsius: i32,
        #[worth(since = 2)]
        pub humidity: u16,
    }

    #[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
    #[worth(name = "acme.station")]
    pub struct Station {
        pub reading: Reading,
        pub history: Vec<Reading>,
        pub sibling: u32,
    }
}

mod v4 {
    use worth_query_decl::WorthBinaryValue;

    /// A later build's layout, which a version-3 reader cannot know.
    #[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
    #[worth(name = "acme.reading", version = 4)]
    pub struct Reading {
        pub celsius: i32,
        #[worth(since = 2)]
        pub humidity: u8,
        #[worth(since = 3)]
        pub sensor: u16,
        #[worth(since = 4)]
        pub battery: u8,
    }
}

const STORED: DecodeBudget = DecodeBudget::STORED;

fn column<T: WorthBinaryValue>(value: &T) -> Vec<u8> {
    encode_column(value).expect("encodes").into_vec()
}

#[test]
fn a_retyped_historical_field_and_a_future_layout_are_refused() {
    let retyped = retyped::Reading {
        celsius: 1,
        humidity: 2,
    };
    let future = v4::Reading {
        celsius: 1,
        humidity: 2,
        sensor: 3,
        battery: 4,
    };
    let nested = column(&retyped::Station {
        reading: retyped.clone(),
        history: vec![],
        sibling: 5,
    });
    for (bytes, found) in [
        (column(&retyped), retyped::Reading::FINGERPRINT),
        (column(&future), v4::Reading::FINGERPRINT),
    ] {
        assert_eq!(
            decode_evolved::<v3::Reading>(&bytes, STORED),
            Err(ValueError::FingerprintMismatch {
                expected: v3::Reading::FINGERPRINT.wire_tag(),
                found: found.wire_tag(),
            })
        );
    }
    assert_eq!(
        decode_evolved::<v3::Station>(&nested, STORED),
        Err(ValueError::FingerprintMismatch {
            expected: v3::Reading::FINGERPRINT.wire_tag(),
            found: retyped::Reading::FINGERPRINT.wire_tag(),
        })
    );
}

#[test]
fn a_truncated_column_never_decodes_at_any_offset() {
    let current = v3::Station {
        reading: reading(3),
        history: vec![reading(4)],
        sibling: 6,
    };
    let earlier = v2::Reading {
        celsius: 1,
        humidity: 2,
    };
    for bytes in [column(&station_v2()), column(&current)] {
        for end in 0..bytes.len() {
            let prefix = &bytes[..end];
            assert!(
                decode_evolved::<v3::Station>(prefix, STORED).is_err(),
                "{end}"
            );
            assert!(
                decode_evolved::<v2::Station>(prefix, STORED).is_err(),
                "{end}"
            );
        }
    }
    let bytes = column(&earlier);
    for end in 0..bytes.len() {
        assert!(decode_evolved::<v3::Reading>(&bytes[..end], STORED).is_err());
    }
}

#[test]
fn bytes_a_frame_or_a_column_does_not_account_for_are_refused() {
    let station = v3::Station {
        reading: reading(-1),
        history: vec![],
        sibling: 9,
    };
    let bytes = column(&station);
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert_eq!(
        decode_evolved::<v3::Station>(&trailing, STORED),
        Err(ValueError::TrailingBytes { extra: 1 })
    );
    // The reading's frame (length at 8..12, 15 bytes long) claims one more
    // byte, which is inserted at its end: the frame holds a byte its
    // layout does not read, and nothing after it moves.
    let mut padded = bytes.clone();
    padded[8..12].copy_from_slice(&16_u32.to_le_bytes());
    padded.insert(12 + 15, 0xAA);
    assert_eq!(
        decode_evolved::<v3::Station>(&padded, STORED),
        Err(ValueError::TrailingBytes { extra: 1 })
    );
    // A frame one byte short ends inside the sensor, never at a field
    // boundary an earlier layout could end on.
    let mut short = bytes.clone();
    short[8..12].copy_from_slice(&14_u32.to_le_bytes());
    assert_eq!(
        decode_evolved::<v3::Station>(&short, STORED),
        Err(ValueError::Truncated {
            needed: 2,
            available: 1
        })
    );
    let mut overlong = bytes;
    overlong[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        decode_evolved::<v3::Station>(&overlong, STORED),
        Err(ValueError::CountExceedsInput { .. })
    ));
}

#[test]
fn every_corrupted_frame_length_or_wire_tag_is_refused() {
    let bytes = column(&station_v2());
    // [0..8 station tag][8..20 reading frame length and tag][20..25 fields]
    // [25..29 history count], then each 17-byte history frame.
    let mut guarded: Vec<usize> = (0..20).collect();
    for item in 0..2 {
        guarded.extend(29 + 17 * item..29 + 17 * item + 12);
    }
    for at in guarded {
        for bit in 0..8 {
            let mut flipped = bytes.clone();
            flipped[at] ^= 1 << bit;
            assert!(
                decode_evolved::<v3::Station>(&flipped, STORED).is_err(),
                "a flip of bit {bit} at byte {at} was admitted"
            );
        }
    }
}

#[test]
fn framed_values_spend_the_depth_items_and_bytes_budget_before_their_work() {
    let bytes = column(&station_v2());
    let shallow = DecodeBudget::new(STORED.bytes(), 1, STORED.items());
    assert_eq!(
        decode_evolved::<v3::Station>(&bytes, shallow),
        Err(ValueError::OverBudget {
            what: "depth",
            maximum: 1
        })
    );
    let list = column(&vec![reading(1), reading(2), reading(3)]);
    let few = DecodeBudget::new(STORED.bytes(), STORED.depth(), 2);
    assert_eq!(
        decode_evolved::<Vec<v3::Reading>>(&list, few),
        Err(ValueError::OverBudget {
            what: "items",
            maximum: 2
        })
    );
    let short = DecodeBudget::new(bytes.len() - 1, STORED.depth(), STORED.items());
    assert!(matches!(
        decode_evolved::<v3::Station>(&bytes, short),
        Err(ValueError::OverBudget { what: "bytes", .. })
    ));
}

fn upgraded(earlier: &v2::Reading) -> v3::Reading {
    v3::Reading {
        celsius: earlier.celsius,
        humidity: earlier.humidity,
        sensor: calibrated(),
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn every_earlier_station_decodes_evolved_to_its_upgrade(
        readings in proptest::collection::vec((any::<i32>(), any::<u8>()), 1..6),
        sibling in any::<u32>(),
    ) {
        let readings: Vec<v2::Reading> = readings
            .into_iter()
            .map(|(celsius, humidity)| v2::Reading { celsius, humidity })
            .collect();
        let earlier = v2::Station {
            reading: readings[0].clone(),
            history: readings[1..].to_vec(),
            sibling,
        };
        let decoded: v3::Station = decode_evolved(&column(&earlier), STORED).unwrap();
        prop_assert_eq!(&decoded.reading, &upgraded(&earlier.reading));
        prop_assert_eq!(decoded.history, earlier.history.iter().map(upgraded).collect::<Vec<_>>());
        prop_assert_eq!(decoded.sibling, sibling);
        let current = v3::Station { history: vec![], ..decoded };
        let bytes = column(&current);
        prop_assert_eq!(column(&decode_admitted::<v3::Station>(&bytes, STORED).unwrap()), bytes);
    }
}
