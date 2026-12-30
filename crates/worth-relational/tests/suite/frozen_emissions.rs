//! Exercise the same nested map used for emitted rows and their fields.
#[path = "../../src/schema/producer_reads/frozen.rs"]
mod frozen;

use frozen::Frozen;
use std::collections::BTreeMap;
use std::io::Write;
use std::sync::Arc;
use worth_value::{decode_admitted, encode_column, DecodeBudget, Error};

#[test]
fn graph_forks_share_the_entire_row_and_field_arrays() {
    let cell = Arc::new(1);
    let map: BTreeMap<_, _> = (0..1024)
        .map(|i| (i, BTreeMap::from([(1, cell.clone())])))
        .collect();
    let before = Arc::strong_count(&cell);
    let copy = map.clone();
    let deep = Arc::strong_count(&cell) - before;
    drop(copy);
    let rows: Frozen<_, _> = map
        .into_iter()
        .map(|(k, v)| (k, Frozen::from(v)))
        .collect::<BTreeMap<_, _>>()
        .into();
    let fork = rows.clone();
    let shared = Arc::strong_count(&cell) - before;
    writeln!(
        std::io::stdout(),
        "1024 rows payload Arc clones map={deep} frozen={shared}"
    )
    .unwrap();
    assert_eq!((deep, shared), (1024, 0));
    assert!(std::ptr::eq(rows.get(&42).unwrap(), fork.get(&42).unwrap()));
    let (ready, mut delayed) = fork.partition(|k| k % 2 == 0);
    assert_eq!(
        ready.keys().copied().collect::<Vec<_>>(),
        (1..1024).step_by(2).collect::<Vec<_>>()
    );
    assert!(!delayed.is_empty() && delayed.contains_key(&42));
    assert_eq!(delayed.values().count(), 512);
    for fields in delayed.values_mut() {
        *fields = Frozen::default();
    }
    assert!(!fork.get(&42).unwrap().is_empty());
}

#[test]
fn frozen_rows_keep_canonical_map_bytes_and_reject_repeated_or_descending_keys() {
    let fields = BTreeMap::from([(1u32, 10u64), (4, 9)]);
    let map = BTreeMap::from([(7u32, fields.clone())]);
    let frozen = Frozen::from(BTreeMap::from([(7u32, Frozen::from(fields))]));
    let encoded = encode_column(&frozen).unwrap();
    assert_eq!(encoded.as_bytes(), encode_column(&map).unwrap().as_bytes());
    assert_eq!(encoded.decode().unwrap(), frozen);
    for last in [1u32, 2] {
        let mut bytes = encode_column(&BTreeMap::from([(2u32, 10u64), (3, 11)]))
            .unwrap()
            .into_vec();
        let at = bytes.len() - 12;
        bytes[at..at + 4].copy_from_slice(&last.to_le_bytes());
        assert!(matches!(
            decode_admitted::<Frozen<u32, u64>>(&bytes, DecodeBudget::STORED),
            Err(Error::NonCanonical { .. })
        ));
    }
}

#[test]
fn point_dependencies_pay_for_one_row_key() {
    use std::mem::size_of;
    use worth_relational::RowKey;
    let bytes = size_of::<worth_signal::SettledRead<RowKey>>();
    let key = size_of::<RowKey>();
    writeln!(std::io::stdout(), "point read bytes={bytes} row key={key}").unwrap();
    assert!(bytes <= key + 48);
}

#[test]
fn keyed_requests_distinguish_local_keys_and_reject_malformed_wire_tags() {
    use worth_relational::EmittedEndpoint;
    use worth_value::{InlineBytes, WorthBinaryValue};
    let fp = EmittedEndpoint::FINGERPRINT;
    assert_eq!(
        (fp.namespace(), fp.version()),
        ("worth.emitted_endpoint", 2)
    );
    let key = InlineBytes::try_new(*b"key").unwrap();
    let target = EmittedEndpoint::Keyed(key.clone());
    let local = EmittedEndpoint::Local(key);
    let bytes = encode_column(&target).unwrap();
    assert_eq!(bytes.decode().unwrap(), target);
    assert_ne!(bytes.as_bytes(), encode_column(&local).unwrap().as_bytes());
    let mut invalid = bytes.into_vec();
    for n in 0..invalid.len() {
        assert!(decode_admitted::<EmittedEndpoint>(&invalid[..n], DecodeBudget::STORED).is_err());
    }
    invalid.push(0);
    assert!(decode_admitted::<EmittedEndpoint>(&invalid, DecodeBudget::STORED).is_err());
    invalid.pop();
    assert_eq!(invalid[8], 2);
    invalid[8] = 3;
    assert!(matches!(
        decode_admitted::<EmittedEndpoint>(&invalid, DecodeBudget::STORED),
        Err(Error::NonCanonical { .. })
    ));
}

#[test]
fn keyed_edge_suffix_is_versioned_complete_and_strictly_ordered() {
    use worth_id::{EntityId, SchemaAspectId, TableId};
    use worth_relational::{cell, validate_emission, RowKey, SystemCluster};
    use worth_value::{InlineBytes, Value};
    let id = EntityId::new(TableId::new(8), 1, 1);
    let key = RowKey::system(SystemCluster::Emissions, id, SchemaAspectId::new(20)).with_item(id);
    let bytes = |n| Value::Bytes(InlineBytes::from_array(&[n]));
    let row = |v, a, b| {
        vec![
            bytes(7),
            Value::UInt(2),
            bytes(v),
            Value::UInt(a),
            Value::Entity(id),
            bytes(9),
            Value::UInt(b),
            Value::Entity(id),
            bytes(11),
        ]
    };
    validate_emission(&key, &cell(row(1, 1, 2))).unwrap();
    for bad in [
        row(2, 1, 2),
        row(1, 1, 1),
        row(1, 2, 1),
        row(1, 1, u64::MAX),
    ] {
        assert!(validate_emission(&key, &cell(bad)).is_err());
    }
    let valid = row(1, 1, 2);
    for n in 2..valid.len() {
        assert!(validate_emission(&key, &cell(valid[..n].to_vec())).is_err());
    }
    for count in [0, 1, 3, u64::MAX] {
        let mut bad = valid.clone();
        bad[1] = Value::UInt(count);
        assert!(validate_emission(&key, &cell(bad)).is_err());
    }
    // A keeper whose key equals the version byte remains unambiguous.
    let mut renamed = vec![bytes(7), bytes(1)];
    validate_emission(&key, &cell(renamed.clone())).unwrap();
    renamed.extend_from_slice(&valid[1..]);
    validate_emission(&key, &cell(renamed)).unwrap();
}
