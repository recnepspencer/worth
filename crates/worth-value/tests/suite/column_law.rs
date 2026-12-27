//! Law 17: every value round-trips, and every accepted byte string is the
//! canonical encoding of what it decodes to.
use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;
use worth_id::{CommitSeq, EntityId, RecoveryEpoch, Stamp, TableId};
use worth_value::{
    decode_admitted, encode_column, BigInt, BlobRef, CanonicalF64, CivilDate, Decimal,
    DecodeBudget, InlineBytes, PersistentNameId, Timestamp, Value, WorthBinaryValue,
};

fn value() -> impl Strategy<Value = Value> {
    prop_oneof![
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::Int),
        any::<u64>().prop_map(Value::UInt),
        any::<u64>().prop_filter_map("finite", |bits| CanonicalF64::from_bits(bits)
            .ok()
            .map(Value::Float)),
        (-10i128.pow(20)..10i128.pow(20), 0u8..=18).prop_map(
            |(coefficient, scale)| Value::decimal(Decimal::new(coefficient, scale).unwrap())
        ),
        any::<i128>().prop_map(|value| Value::big_int(BigInt::from_i128(value))),
        ".{0,12}".prop_map(Value::text),
        prop::collection::vec(any::<u8>(), 0..24)
            .prop_map(|bytes| Value::Bytes(InlineBytes::try_new(bytes).unwrap())),
        (-1_000_000i32..1_000_000)
            .prop_map(|days| Value::Date(CivilDate::from_days_since_unix_epoch(days))),
        any::<i64>().prop_map(|micros| Value::Timestamp(Timestamp::from_unix_micros(micros))),
        (any::<u32>(), any::<u64>(), any::<u32>()).prop_map(|(table, slot, generation)| {
            Value::Entity(EntityId::new(TableId::new(table), slot, generation))
        }),
        any::<[u8; 32]>().prop_map(|bytes| Value::name(PersistentNameId::from_bytes(bytes))),
        (any::<[u8; 32]>(), any::<[u8; 32]>(), any::<u64>())
            .prop_map(|(content, root, length)| Value::blob(BlobRef::new(content, root, length))),
        (any::<u32>(), any::<u64>()).prop_map(|(epoch, seq)| {
            Value::Stamp(Stamp::new(RecoveryEpoch::new(epoch), CommitSeq::new(seq)))
        }),
    ]
}

fn round_trips<T: WorthBinaryValue + PartialEq + std::fmt::Debug>(
    value: &T,
) -> Result<(), TestCaseError> {
    let bytes = encode_column(value).unwrap();
    prop_assert_eq!(&bytes.decode().unwrap(), value);
    let again = encode_column(&bytes.decode().unwrap()).unwrap();
    prop_assert_eq!(again.as_bytes(), bytes.as_bytes());
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]
    #[test]
    fn every_value_round_trips_to_identical_bytes(value in value()) {
        round_trips(&value)?;
    }

    #[test]
    fn collections_round_trip_to_identical_bytes(
        values in prop::collection::vec(value(), 0..8),
        map in prop::collection::btree_map(".{0,6}", any::<i64>(), 0..8),
        set in prop::collection::btree_set(any::<u32>(), 0..8),
        maybe in prop::option::of(value()),
    ) {
        round_trips(&values)?;
        round_trips(&map)?;
        round_trips(&set)?;
        round_trips(&maybe)?;
        round_trips(&(values.clone(), maybe.clone()))?;
    }

    #[test]
    fn any_accepted_bytes_are_the_canonical_encoding_of_their_value(
        value in value(),
        tail in prop::collection::vec(any::<u8>(), 0..48),
        flip in any::<prop::sample::Index>(),
        mask in 1u8..,
    ) {
        let prefix = encode_column(&Value::Bool(true)).unwrap().as_bytes()[..8].to_vec();
        let mut forged = prefix.clone();
        forged.extend(&tail);
        if let Ok(decoded) = decode_admitted::<Value>(&forged, DecodeBudget::STORED) {
            let canonical = encode_column(&decoded).unwrap();
            prop_assert_eq!(canonical.as_bytes(), &forged[..]);
        }
        let mut mutated = encode_column(&value).unwrap().into_vec();
        let at = 8 + flip.index(mutated.len() - 8);
        mutated[at] ^= mask;
        if let Ok(decoded) = decode_admitted::<Value>(&mutated, DecodeBudget::STORED) {
            let canonical = encode_column(&decoded).unwrap();
            prop_assert_eq!(canonical.as_bytes(), &mutated[..]);
        }
    }
}

#[test]
fn equal_decimals_have_equal_bytes() {
    let a = Decimal::new(1_500, 3).unwrap();
    let b = Decimal::new(15, 1).unwrap();
    assert_eq!(a, b);
    assert_eq!(encode_column(&a).unwrap(), encode_column(&b).unwrap());
}

#[test]
fn maps_and_sets_encode_in_key_order() {
    let map = BTreeMap::from([(3u32, true), (1, false)]);
    let set = BTreeSet::from([9u64, 2, 5]);
    assert_eq!(encode_column(&map).unwrap().decode().unwrap(), map);
    assert_eq!(encode_column(&set).unwrap().decode().unwrap(), set);
}
