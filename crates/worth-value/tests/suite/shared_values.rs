//! A value is at most 24 bytes, and cloning one shares its payload instead of
//! copying it, without changing equality, ordering or canonical bytes.
use std::sync::Arc;

use worth_id::{CommitSeq, EntityId, HomeId, RecoveryEpoch, Stamp, TableId};
use worth_value::{
    decode_admitted, encode_column, encode_key, seal_secret, BigInt, BlobRef, CanonicalF64,
    CivilDate, Decimal, DecodeBudget, InlineBytes, KmsScope, LocalKmsProvider, PersistentNameId,
    SecretBinding, SecretInput, Timestamp, Value,
};

fn sealed() -> Value {
    let provider = LocalKmsProvider::from_master_key([7; 32]);
    let scope = KmsScope::new("tenant-a").unwrap();
    let binding = SecretBinding {
        home: HomeId::from_bytes([3; 16]),
        entity: EntityId::new(TableId::new(6), 7, 1),
        aspect: "payments",
        field: "card",
        scope: &scope,
    };
    let input = SecretInput::new(&"4111-1111".to_owned()).unwrap();
    Value::secret(seal_secret(&provider, binding, &input).unwrap())
}

/// One value of every kind whose payload lives on the heap.
fn shared_kinds() -> Vec<Value> {
    vec![
        Value::text("a shared label"),
        Value::Bytes(InlineBytes::try_new(vec![9; 40]).unwrap()),
        Value::decimal(Decimal::new(-12_345, 2).unwrap()),
        Value::big_int(BigInt::from_i128(i128::MIN)),
        Value::name(PersistentNameId::from_bytes([5; 32])),
        Value::blob(BlobRef::new([1; 32], [2; 32], 4096)),
        sealed(),
    ]
}

/// One value of every kind, in the order of its wire tag.
fn every_kind() -> Vec<Value> {
    let mut kinds = shared_kinds();
    kinds.extend([
        Value::Bool(true),
        Value::Int(1),
        Value::UInt(1),
        Value::Float(CanonicalF64::from_bits(1).expect("finite fixture")),
        Value::Date(CivilDate::from_days_since_unix_epoch(1)),
        Value::Timestamp(Timestamp::from_unix_micros(1)),
        Value::Entity(EntityId::new(TableId::new(6), 7, 1)),
        Value::Stamp(Stamp::new(RecoveryEpoch::new(1), CommitSeq::new(1))),
    ]);
    kinds.sort_by_key(|value| value.kind().wire_tag());
    kinds
}

fn shares_payload(original: &Value, copy: &Value) -> bool {
    match (original, copy) {
        (Value::Text(a), Value::Text(b)) => Arc::ptr_eq(a, b),
        (Value::Bytes(a), Value::Bytes(b)) => std::ptr::eq(a.as_bytes(), b.as_bytes()),
        (Value::Decimal(a), Value::Decimal(b)) => Arc::ptr_eq(a, b),
        (Value::BigInt(a), Value::BigInt(b)) => Arc::ptr_eq(a, b),
        (Value::Name(a), Value::Name(b)) => Arc::ptr_eq(a, b),
        (Value::Blob(a), Value::Blob(b)) => Arc::ptr_eq(a, b),
        (Value::Secret(a), Value::Secret(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}

#[test]
#[cfg(target_pointer_width = "64")]
fn a_value_is_twenty_four_bytes() {
    assert_eq!(std::mem::size_of::<Value>(), 24);
    assert_eq!(std::mem::size_of::<Option<Value>>(), 24);
    assert_eq!(std::mem::size_of::<InlineBytes>(), 16);
}

/// `BlobLiveSet.lean` traces blobs through this answer.
#[test]
fn only_a_blob_value_keeps_a_blob_alive() {
    let lean = include_str!("../../../../proofs/lean/store/BlobLiveSet.lean");
    let (_, rest) = lean.split_once("def kindVector ").unwrap();
    let (_, rest) = rest.split_once(":= [").unwrap();
    let (flags, _) = rest.split_once(']').unwrap();
    let modeled: Vec<bool> = flags.split(',').map(|flag| flag.trim() == "1").collect();
    let kinds = every_kind();
    assert!(kinds
        .iter()
        .map(|value| usize::from(value.kind().wire_tag()))
        .eq(0..modeled.len()));
    let held: Vec<bool> = kinds
        .iter()
        .map(|value| value.held_blob().is_some())
        .collect();
    assert_eq!(held, modeled);
}

#[test]
fn cloning_a_value_shares_its_payload() {
    for original in shared_kinds() {
        let copy = original.clone();
        assert!(
            shares_payload(&original, &copy),
            "{:?} copied",
            original.kind()
        );
    }
}

#[test]
fn a_shared_clone_keeps_equality_and_canonical_bytes() {
    for original in shared_kinds() {
        let copy = original.clone();
        assert_eq!(copy, original);
        let bytes = encode_column(&original).unwrap();
        assert_eq!(encode_column(&copy).unwrap().as_bytes(), bytes.as_bytes());
        let decoded: Value = decode_admitted(bytes.as_bytes(), DecodeBudget::STORED).unwrap();
        assert_eq!(decoded, original);
        assert!(!shares_payload(&original, &decoded));
    }
}

#[test]
fn shared_text_encodes_and_orders_as_owned_text() {
    let words = ["", "a", "ab", "b", "zebra", "\u{e9}t\u{e9}", "a\0b"];
    for word in words {
        let shared: Arc<str> = Arc::from(word);
        let owned = word.to_owned();
        assert_eq!(
            encode_column(&shared).unwrap().as_bytes(),
            encode_column(&owned).unwrap().as_bytes()
        );
        assert_eq!(
            encode_key(&shared).as_bytes(),
            encode_key(&owned).as_bytes()
        );
        assert_eq!(encode_key(&shared).decode().unwrap(), shared);
    }
    let mut shared: Vec<Arc<str>> = words.iter().copied().map(Arc::from).collect();
    let mut owned: Vec<String> = words.iter().copied().map(str::to_owned).collect();
    shared.sort();
    owned.sort();
    assert!(shared
        .iter()
        .map(|word| &**word)
        .eq(owned.iter().map(String::as_str)));
    let keys: Vec<_> = shared
        .iter()
        .map(|word| encode_key(word).as_bytes().to_vec())
        .collect();
    assert!(keys.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn shared_numbers_order_as_their_contents() {
    let decimals =
        ["-2.5", "-1", "0", "0.01", "1.5", "12"].map(|text| text.parse::<Decimal>().unwrap());
    assert!(decimals
        .map(Arc::new)
        .windows(2)
        .all(|pair| pair[0] < pair[1]));
    let integers = [i128::MIN, -1, 0, 1, i128::MAX].map(BigInt::from_i128);
    assert!(integers
        .map(Arc::new)
        .windows(2)
        .all(|pair| pair[0] < pair[1]));
}
