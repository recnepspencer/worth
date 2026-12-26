//! Stored fields against their Lean models: which of them hold a blob
//! (`BlobLiveSet.lean`), and when two of them are equal whether or not
//! either has its bytes in memory (`SpillEqualitySeam.lean`).

use worth_id::{CommitSeq, EntityId, HomeId, RecoveryEpoch, Stamp, TableId};
use worth_relational::{cell, StoredCell, SPILL_THRESHOLD_BYTES};
use worth_value::{
    decode_admitted, encode_column, seal_secret, BigInt, BlobRef, CanonicalF64, CivilDate, Decimal,
    DecodeBudget, InlineBytes, KmsScope, LocalKmsProvider, PersistentNameId, SecretBinding,
    SecretInput, Timestamp, Value,
};

const LIVE: &str = include_str!("../../../../proofs/lean/store/BlobLiveSet.lean");
const EQUALITY: &str = include_str!("../../../../proofs/lean/store/SpillEqualitySeam.lean");

pub(super) fn lean_vector(lean: &str, name: &str) -> Vec<u64> {
    let start = lean.find(&format!("def {name} ")).expect("the vector");
    let open = start + lean[start..].find('[').expect("a list") + 1;
    let close = open + lean[open..].find(']').expect("a closed list");
    lean[open..close]
        .split(',')
        .map(|n| n.trim().parse().expect("a decimal number"))
        .collect()
}

fn bytes(length: usize, fill: u8) -> Value {
    Value::Bytes(InlineBytes::try_new(vec![fill; length]).unwrap())
}

fn text(length: usize, fill: u8) -> Value {
    Value::text(String::from_utf8(vec![fill; length]).unwrap())
}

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

/// One short value of every kind, in the order of its wire tag.
fn every_kind() -> Vec<Value> {
    let mut kinds = vec![
        Value::text("a label"),
        bytes(40, 9),
        Value::decimal(Decimal::new(-12_345, 2).unwrap()),
        Value::big_int(BigInt::from_i128(i128::MIN)),
        Value::name(PersistentNameId::from_bytes([5; 32])),
        Value::blob(BlobRef::new([1; 32], [2; 32], 4096)),
        sealed(),
        Value::Bool(true),
        Value::Int(1),
        Value::UInt(1),
        Value::Float(CanonicalF64::from_bits(1).expect("finite fixture")),
        Value::Date(CivilDate::from_days_since_unix_epoch(1)),
        Value::Timestamp(Timestamp::from_unix_micros(1)),
        Value::Entity(EntityId::new(TableId::new(6), 7, 1)),
        Value::Stamp(Stamp::new(RecoveryEpoch::new(1), CommitSeq::new(1))),
    ];
    kinds.sort_by_key(|value| value.kind().wire_tag());
    kinds
}

/// The one-field row `value` enters, as a transaction holds it.
fn entered(value: &Value) -> StoredCell {
    cell(vec![value.clone()])
}

/// A row as a page read back cold holds it: no long field's bytes.
fn reopened(row: &StoredCell) -> StoredCell {
    decode_admitted(&image(row), DecodeBudget::STORED).unwrap()
}

fn image(row: &StoredCell) -> Vec<u8> {
    encode_column(row).unwrap().into_vec()
}

fn holds(row: &StoredCell) -> u64 {
    let field = row.slot(0).expect("one field");
    assert_eq!(
        row.held_blobs().count(),
        usize::from(field.held_blob().is_some())
    );
    u64::from(field.held_blob().is_some())
}

#[test]
fn a_stored_field_holds_a_blob_only_as_a_blob_or_as_a_long_field() {
    let mut fields = every_kind();
    assert!(fields
        .iter()
        .map(|value| usize::from(value.kind().wire_tag()))
        .eq(0..fields.len()));
    fields.extend([
        bytes(SPILL_THRESHOLD_BYTES, 1),
        text(SPILL_THRESHOLD_BYTES, 1),
    ]);
    let rows: Vec<StoredCell> = fields.iter().map(entered).collect();
    let held: Vec<u64> = rows.iter().map(holds).collect();
    let cold: Vec<u64> = rows.iter().map(|row| holds(&reopened(row))).collect();
    let modeled = lean_vector(LIVE, "storedValueVector");
    assert_eq!(held, modeled[..fields.len()]);
    assert_eq!(cold, held, "a field read back cold holds what it held");
}

#[test]
fn stored_fields_are_equal_as_their_values_are_in_memory_or_out() {
    let limit = SPILL_THRESHOLD_BYTES;
    let samples = [
        bytes(limit - 1, 1),
        bytes(limit, 1),
        bytes(limit, 2),
        text(limit, 1),
        bytes(limit + 1, 1),
        text(limit - 1, 1),
    ];
    let rows: Vec<StoredCell> = samples.iter().map(entered).collect();
    let cold: Vec<StoredCell> = rows.iter().map(reopened).collect();
    let mut found = Vec::new();
    for mine in &rows {
        found.extend(cold.iter().map(|theirs| u64::from(mine == theirs)));
    }
    let spills = |row: &StoredCell| row.slot(0).is_some_and(|field| field.spill().is_some());
    found.extend(rows.iter().map(|row| u64::from(spills(row))));
    let same = rows.iter().zip(&cold);
    found.extend(same.map(|(mine, theirs)| u64::from(image(mine) == image(theirs))));
    assert_eq!(found, lean_vector(EQUALITY, "equalityVector"));
    for (row, value) in cold.iter().zip(&samples) {
        // A long field read back cold has no bytes to show; a short one does.
        assert_eq!(row.inline().is_some(), !spills(row));
        assert_eq!(
            row.inline(),
            row.inline().map(|_| std::slice::from_ref(value))
        );
    }
}

/// `image` with its first run of `from` replaced by `to`.
fn patched(image: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let at = (image.windows(from.len()))
        .position(|run| run == from)
        .expect("the image holds the bytes to tamper with");
    [&image[..at], to, &image[at + from.len()..]].concat()
}

fn refused(image: &[u8], why: &str) {
    let read = decode_admitted::<StoredCell>(image, DecodeBudget::STORED);
    assert!(read.is_err(), "{why}: {read:?}");
}

#[test]
fn a_tampered_stored_field_is_refused_as_it_is_read() {
    let limit = SPILL_THRESHOLD_BYTES;
    let length = |bytes: usize| u64::try_from(bytes).unwrap().to_le_bytes();
    // A short field's image is its value's own bytes, less the eight of
    // their type, behind the cell's framing. A long value's bytes behind
    // that framing claim a long field held in place.
    let nested = |value: &Value| encode_column(value).unwrap().into_vec().split_off(8);
    let short = bytes(limit - 1, 1);
    let framing = image(&entered(&short));
    let frame = framing
        .strip_suffix(nested(&short).as_slice())
        .expect("framing");
    assert_eq!(reopened(&entered(&short)), entered(&short));
    refused(
        &[frame, &nested(&bytes(limit, 1))].concat(),
        "a long field held in place",
    );

    let spilled = image(&entered(&bytes(limit, 1)));
    assert!(spilled.len() < 128, "a reference, not the bytes");
    assert_eq!(
        reopened(&entered(&bytes(limit, 1))),
        entered(&bytes(limit, 1))
    );
    let shorter = patched(&spilled, &length(limit), &length(limit - 1));
    refused(&shorter, "a reference to a field short enough to stay");
    let endless = patched(&spilled, &length(limit), &u64::MAX.to_le_bytes());
    refused(&endless, "a reference past what a stored field may hold");
    let mut forged = spilled.clone();
    let digest = forged.len() - 73;
    forged[digest] ^= 1;
    refused(&forged, "a reference whose digests disagree");
}
