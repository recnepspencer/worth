//! Additive evolution through `#[worth(since = N)]`: every earlier layout
//! keeps the fingerprint its own build declared, decodes through
//! `decode_evolved` with the declared defaults, and is refused by the
//! canonical `decode_admitted`. Nested, an evolved value is framed, so an
//! enclosing value keeps its fingerprint as the nested type evolves and its
//! later fields never move.

use worth_query_decl::lowering::{decode_admitted, encode_column, DecodeBudget, ValueError};
use worth_query_decl::{
    lowering::decode_evolved, lowering::ColumnWriter, lowering::TypeFingerprint, WorthBinaryValue,
};

pub(crate) mod v1 {
    use worth_query_decl::WorthBinaryValue;

    #[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
    #[worth(name = "acme.reading")]
    pub struct Reading {
        pub celsius: i32,
    }

    #[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
    #[worth(name = "acme.station")]
    pub struct Station {
        pub reading: Reading,
        pub history: Vec<Reading>,
        pub sibling: u32,
    }
}

pub(crate) mod v2 {
    use worth_query_decl::WorthBinaryValue;

    #[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
    #[worth(name = "acme.reading", version = 2)]
    pub struct Reading {
        pub celsius: i32,
        #[worth(since = 2)]
        pub humidity: u8,
    }

    #[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
    #[worth(name = "acme.station")]
    pub struct Station {
        pub reading: Reading,
        pub history: Vec<Reading>,
        pub sibling: u32,
    }
}

pub(crate) mod v3 {
    use worth_query_decl::WorthBinaryValue;

    #[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
    #[worth(name = "acme.reading", version = 3)]
    pub struct Reading {
        pub celsius: i32,
        #[worth(since = 2)]
        pub humidity: u8,
        #[worth(since = 3, default = "super::calibrated")]
        pub sensor: u16,
    }

    #[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
    #[worth(name = "acme.station")]
    pub struct Station {
        pub reading: Reading,
        pub history: Vec<Reading>,
        pub sibling: u32,
    }

    /// A tuple struct evolves the same way as a named one.
    #[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
    #[worth(name = "acme.pair", version = 2)]
    pub struct Pair(pub u32, #[worth(since = 2)] pub u8);
}

/// The sensor a reading written before version 3 was taken with.
pub(crate) fn calibrated() -> u16 {
    7
}

pub(crate) fn reading(celsius: i32) -> v3::Reading {
    v3::Reading {
        celsius,
        humidity: 40,
        sensor: 3,
    }
}

pub(crate) fn station_v2() -> v2::Station {
    let reading = |celsius| v2::Reading {
        celsius,
        humidity: 55,
    };
    v2::Station {
        reading: reading(-4),
        history: vec![reading(1), reading(2)],
        sibling: 0xDEAD_BEEF,
    }
}

fn column<T: WorthBinaryValue>(value: &T) -> Vec<u8> {
    encode_column(value).expect("encodes").into_vec()
}

fn tag(fingerprint: TypeFingerprint) -> [u8; 8] {
    fingerprint.wire_tag().to_le_bytes()
}

#[test]
fn every_earlier_layout_carries_the_fingerprint_its_own_build_declared() {
    assert_eq!(
        v3::Reading::ADMITTED_HISTORICAL,
        &[(1, v1::Reading::FINGERPRINT), (2, v2::Reading::FINGERPRINT)]
    );
    assert_eq!(
        v2::Reading::ADMITTED_HISTORICAL,
        &[(1, v1::Reading::FINGERPRINT)]
    );
    assert!(v1::Reading::ADMITTED_HISTORICAL.is_empty());
    assert!(!v1::Reading::FINGERPRINT.is_framed());
    assert!(v2::Reading::FINGERPRINT.is_framed() && v3::Reading::FINGERPRINT.is_framed());
    assert_eq!(v3::Reading::FINGERPRINT.version(), 3);
    // A framed field folds its lineage, so the station's wire tag does not
    // move as the reading evolves, while its identity names the reading it
    // holds; the unframed v1 reading folded its full tag, so that station
    // is a different layout.
    let (v2_station, v3_station) = (v2::Station::FINGERPRINT, v3::Station::FINGERPRINT);
    assert_eq!(v2_station.wire_tag(), v3_station.wire_tag());
    assert_ne!(v2_station.identity_tag(), v3_station.identity_tag());
    assert_ne!(v1::Station::FINGERPRINT.wire_tag(), v3_station.wire_tag());
    // A frame adds a length and a tag around the version-1 fields.
    assert_eq!(v3::Reading::MIN_WIRE_BYTES, ColumnWriter::FRAME_BYTES + 4);
}

#[test]
fn earlier_top_level_columns_decode_evolved_with_their_declared_defaults() {
    let first = column(&v1::Reading { celsius: 21 });
    let second = column(&v2::Reading {
        celsius: 22,
        humidity: 60,
    });
    let expect = |celsius, humidity| v3::Reading {
        celsius,
        humidity,
        sensor: calibrated(),
    };
    let budget = DecodeBudget::STORED;
    assert_eq!(
        decode_evolved::<v3::Reading>(&first, budget).unwrap(),
        expect(21, 0)
    );
    assert_eq!(
        decode_evolved::<v3::Reading>(&second, budget).unwrap(),
        expect(22, 60)
    );
    for earlier in [&first, &second] {
        assert!(matches!(
            decode_admitted::<v3::Reading>(earlier, budget),
            Err(ValueError::FingerprintMismatch { .. })
        ));
    }
    // A re-encode writes the current layout; the current layout is
    // canonical, its bytes the encoding of what they decode to.
    let upgraded = column(&decode_evolved::<v3::Reading>(&first, budget).unwrap());
    assert_eq!(upgraded[..8], tag(v3::Reading::FINGERPRINT));
    let current = column(&reading(5));
    let decoded: v3::Reading = decode_admitted(&current, budget).unwrap();
    assert_eq!((decoded.clone(), column(&decoded)), (reading(5), current));
    let pair = column(&v3::Pair(9, 1));
    assert_eq!(
        decode_admitted::<v3::Pair>(&pair, budget).unwrap(),
        v3::Pair(9, 1)
    );
}

#[test]
fn a_nested_evolved_value_is_framed_and_its_siblings_stay_in_place() {
    let station = v3::Station {
        reading: reading(-1),
        history: vec![],
        sibling: 9,
    };
    // [station tag][u32 frame length 15][reading tag][celsius][humidity]
    // [sensor][u32 history count 0][sibling]
    let mut expected = tag(v3::Station::FINGERPRINT).to_vec();
    expected.extend(15_u32.to_le_bytes());
    expected.extend(tag(v3::Reading::FINGERPRINT));
    expected.extend((-1_i32).to_le_bytes());
    expected.push(40);
    expected.extend(3_u16.to_le_bytes());
    expected.extend(0_u32.to_le_bytes());
    expected.extend(9_u32.to_le_bytes());
    assert_eq!(column(&station), expected);
}

#[test]
fn nested_earlier_layouts_decode_evolved_in_structs_and_lists() {
    let bytes = column(&station_v2());
    let budget = DecodeBudget::STORED;
    let upgrade = |celsius| v3::Reading {
        celsius,
        humidity: 55,
        sensor: calibrated(),
    };
    assert_eq!(
        decode_evolved::<v3::Station>(&bytes, budget).unwrap(),
        v3::Station {
            reading: upgrade(-4),
            history: vec![upgrade(1), upgrade(2)],
            sibling: 0xDEAD_BEEF,
        }
    );
    let list = column(&vec![station_v2().reading]);
    assert_eq!(
        decode_evolved::<Vec<v3::Reading>>(&list, budget).unwrap(),
        vec![upgrade(-4)]
    );
    // Canonical decoding admits only current frames, wherever they nest.
    let found = v2::Reading::FINGERPRINT.wire_tag();
    for refusal in [
        decode_admitted::<v3::Station>(&bytes, budget).map(drop),
        decode_admitted::<Vec<v3::Reading>>(&list, budget).map(drop),
    ] {
        assert_eq!(
            refusal,
            Err(ValueError::FingerprintMismatch {
                expected: v3::Reading::FINGERPRINT.wire_tag(),
                found
            })
        );
    }
}

#[test]
fn a_station_written_before_its_reading_was_framed_is_refused_not_misread() {
    let bytes = column(&v1::Station {
        reading: v1::Reading { celsius: 1 },
        history: vec![],
        sibling: 2,
    });
    assert!(matches!(
        decode_evolved::<v3::Station>(&bytes, DecodeBudget::STORED),
        Err(ValueError::FingerprintMismatch { .. })
    ));
}

/// A gauge whose version 2 was a breaking change: the same field, read in
/// other units. Version 3 then appends a field.
mod regauged {
    use worth_query_decl::WorthBinaryValue;

    #[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
    #[worth(name = "acme.gauge")]
    pub struct Millibar {
        pub pressure: i32,
    }

    #[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
    #[worth(name = "acme.gauge", version = 2)]
    pub struct Pascal {
        pub pressure: i32,
    }

    #[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
    #[worth(name = "acme.gauge", version = 3)]
    pub struct Gauge {
        pub pressure: i32,
        #[worth(since = 3)]
        pub sensor: u8,
    }
}

#[test]
fn evolution_admits_layouts_from_the_version_before_the_first_appended_field() {
    use regauged::{Gauge, Millibar, Pascal};
    let versions: Vec<u16> = Gauge::ADMITTED_HISTORICAL.iter().map(|(v, _)| *v).collect();
    assert_eq!(versions, [2]);
    let pascal = column(&Pascal { pressure: 101_325 });
    let upgraded = Gauge {
        pressure: 101_325,
        sensor: 0,
    };
    assert_eq!(
        decode_evolved::<Gauge>(&pascal, DecodeBudget::STORED),
        Ok(upgraded)
    );
    // Version 1 predates the breaking change: same field types, other units.
    let millibar = column(&Millibar { pressure: 1013 });
    assert_eq!(
        decode_evolved::<Gauge>(&millibar, DecodeBudget::STORED),
        Err(ValueError::FingerprintMismatch {
            expected: Gauge::FINGERPRINT.wire_tag(),
            found: Millibar::FINGERPRINT.wire_tag(),
        })
    );
}
