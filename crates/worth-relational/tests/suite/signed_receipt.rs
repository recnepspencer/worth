use worth_id::{EntityId, TableId};
use worth_relational::{cell, validate_keyed_row, RowKey, SystemCluster, NEVER_RETIRED, PRESENCE};
use worth_value::{RawBytes, Timestamp, Value};
fn bytes<const N: usize>(x: u8) -> Value {
    Value::Bytes(RawBytes::from_array(&[x; N]))
}

#[test]
fn signed_checkpoint_requires_the_final_node_and_exact_field_widths() {
    let id = EntityId::new(TableId::new(1), 1, 0);
    let key = RowKey::system(SystemCluster::KeyedRuns, id, PRESENCE);
    let valid = |v: &[Value]| validate_keyed_row(&key, &cell(v.to_vec())).is_ok();
    let signed = [
        Value::Entity(id),
        bytes::<32>(2),
        Value::Timestamp(NEVER_RETIRED),
        Value::UInt(1),
        bytes::<32>(3),
        Value::Entity(id),
        Value::text("test.publish"),
        Value::UInt(1),
        bytes::<32>(4),
        bytes::<5>(9),
        Value::UInt(2),
        Value::UInt(3),
    ];
    assert!(valid(&signed));
    for len in 0..signed.len() {
        assert!(!valid(&signed[..len]));
    }
    for (i, value) in [
        (1, bytes::<31>(2)),
        (2, Value::Timestamp(Timestamp::from_unix_micros(1))),
        (3, Value::UInt(2)),
        (3, Value::UInt(3)),
        (4, bytes::<33>(3)),
        (5, Value::UInt(4)),
        (6, Value::text("")),
        (7, Value::UInt(65536)),
        (8, bytes::<31>(4)),
    ] {
        let mut bad = signed.clone();
        bad[i] = value;
        assert!(!valid(&bad), "field {i}");
    }
    let mut pending = signed[..8].to_vec();
    pending[3] = Value::UInt(2);
    pending.extend_from_slice(&signed[9..]);
    assert!(!valid(&pending));
    let mut ordinary = signed[..3].to_vec();
    ordinary.extend([
        Value::UInt(0),
        bytes::<5>(9),
        Value::UInt(0),
        Value::UInt(0),
    ]);
    assert!(valid(&ordinary));
    ordinary[5] = Value::UInt(3);
    ordinary[6] = Value::UInt(9);
    assert!(valid(&ordinary));
    ordinary[6] = Value::UInt(65534);
    assert!(!valid(&ordinary));
    ordinary[6] = Value::UInt(9);
    ordinary.push(bytes::<32>(8));
    assert!(!valid(&ordinary));
}
