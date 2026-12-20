//! Ordered keys sort as bytes exactly as their values sort.
use proptest::prelude::*;
use worth_id::{EntityId, TableId};
use worth_value::{decode_key, encode_key, Error, OrderedKey};

fn sorts_like_values<T: OrderedKey + Clone + std::fmt::Debug>(
    a: &T,
    b: &T,
) -> Result<(), TestCaseError> {
    let (ka, kb) = (encode_key(a), encode_key(b));
    prop_assert_eq!(ka.as_bytes().cmp(kb.as_bytes()), a.cmp(b));
    prop_assert_eq!(&decode_key::<T>(ka.as_bytes()).unwrap(), a);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]
    #[test]
    fn signed_integers_sort_numerically(a in any::<i64>(), b in any::<i64>()) {
        sorts_like_values(&a, &b)?;
    }

    #[test]
    fn strings_with_nul_bytes_sort_lexicographically(a in "[\\x00-\\x02ab]{0,6}", b in "[\\x00-\\x02ab]{0,6}") {
        sorts_like_values(&a, &b)?;
    }

    #[test]
    fn composite_keys_sort_field_by_field(
        a in ("[a\\x00]{0,3}", any::<i32>(), any::<u64>()),
        b in ("[a\\x00]{0,3}", any::<i32>(), any::<u64>()),
    ) {
        sorts_like_values(&a, &b)?;
    }

    #[test]
    fn entity_ids_sort_by_table_slot_and_generation(
        a in (any::<u32>(), any::<u64>(), any::<u32>()),
        b in (any::<u32>(), any::<u64>(), any::<u32>()),
    ) {
        let id = |(table, slot, generation)| EntityId::new(TableId::new(table), slot, generation);
        sorts_like_values(&id(a), &id(b))?;
    }
}

#[test]
fn key_bytes_with_a_trailing_byte_are_refused() {
    let mut bytes = encode_key(&3u32).as_bytes().to_vec();
    bytes.push(0);
    assert!(matches!(
        decode_key::<u32>(&bytes),
        Err(Error::TrailingBytes { extra: 1 })
    ));
}

#[test]
fn directional_bounds_keep_all_ties_at_included_endpoints_after_encoding() {
    use std::ops::RangeBounds;
    use worth_value::{encode_column, KeyRange, Value};

    let key = |n| Value::Int(n).ordered_key().unwrap();
    for backward in [false, true] {
        for inclusive in [false, true] {
            let mut range = KeyRange::gap(key(0), None, backward, inclusive);
            assert_eq!(encode_column(&range).unwrap().decode().unwrap(), range);
            let end = if backward { -2 } else { 2 };
            range.contract(backward, key(end));
            let restored = encode_column(&range).unwrap().decode().unwrap();
            assert_eq!(restored, range);
            assert!(restored.ends_at(backward, &key(end)));
            let entries = restored.entries((0, u64::MAX));
            for n in -3..=3 {
                let inside = if backward {
                    (-2..0).contains(&n)
                } else {
                    (1..=2).contains(&n)
                };
                let expected = inside || (inclusive && n == 0);
                assert_eq!(restored.contains(&key(n)), expected);
                for id in [0, 1, u64::MAX] {
                    assert_eq!(entries.contains(&(key(n), id)), expected);
                }
            }
        }
    }
}

#[test]
fn range_endpoints_are_bounded_byte_runs_in_the_existing_wire_layout() {
    use worth_value::{decode_admitted, encode_column, DecodeBudget, KeyRange, WorthBinaryValue};
    let key = vec![7; 89];
    let range = KeyRange::gap(key.clone(), Some(key.clone()), false, false);
    let mut wire = KeyRange::FINGERPRINT.wire_tag().to_le_bytes().to_vec();
    for included in [0, 1] {
        wire.extend([1, included]);
        wire.extend(89_u32.to_le_bytes());
        wire.extend(&key);
    }
    assert_eq!(encode_column(&range).unwrap().as_bytes(), wire);
    assert_eq!(
        decode_admitted(&wire, DecodeBudget::new(wire.len(), 64, 0)),
        Ok(range)
    );
    assert!(matches!(
        decode_admitted::<KeyRange>(&wire[..wire.len() - 1], DecodeBudget::STORED),
        Err(Error::CountExceedsInput { .. })
    ));
    let length = KeyRange::MAX_KEY_BYTES + 1;
    let too_long = KeyRange::gap(vec![0; length], None, false, true);
    let refused = Error::TooLarge {
        length,
        maximum: KeyRange::MAX_KEY_BYTES,
    };
    assert_eq!(encode_column(&too_long).unwrap_err(), refused);
    let mut forged = KeyRange::FINGERPRINT.wire_tag().to_le_bytes().to_vec();
    forged.extend([1, 1]);
    forged.extend(u32::try_from(length).unwrap().to_le_bytes());
    forged.resize(forged.len() + length + 1, 0);
    assert_eq!(
        decode_admitted::<KeyRange>(&forged, DecodeBudget::STORED),
        Err(refused)
    );
}
