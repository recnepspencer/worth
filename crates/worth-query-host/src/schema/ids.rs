//! Stable identities the lowering derives from declared names: aspect ids,
//! relation kinds and naming-scheme ids, plus the empty-slot marker a row
//! aspect stores for an absent optional field.

use worth_authz::FieldPolicy;
use worth_id::SchemaAspectId;
use worth_value::{Value, ValueKind};

/// The aspect `role` of row `name`: derived from names only, so renaming a
/// Rust type never moves stored rows. Zero is reserved for presence.
pub(super) fn aspect_id(name: &str, role: &str, index: usize) -> SchemaAspectId {
    let mut hash = blake3::Hasher::new();
    hash.update(b"worth.host.aspect\0");
    hash.update(name.as_bytes());
    hash.update(b"\0");
    hash.update(role.as_bytes());
    hash.update(&worth_id::usize_to_u64(index).to_le_bytes());
    SchemaAspectId::new(digest_u32(&hash.finalize()).max(1))
}

/// A 32-bit identity for a declared name in `space`.
pub(crate) fn name_id(space: &str, name: &str) -> u32 {
    let mut hash = blake3::Hasher::new();
    hash.update(b"worth.host.name\0");
    hash.update(space.as_bytes());
    hash.update(b"\0");
    hash.update(name.as_bytes());
    digest_u32(&hash.finalize()).max(1)
}

/// A digest's first four bytes, as a little-endian word.
pub(crate) fn digest_u32(digest: &blake3::Hash) -> u32 {
    let [b0, b1, b2, b3, ..] = *digest.as_bytes();
    u32::from_le_bytes([b0, b1, b2, b3])
}

/// A digest's first eight bytes, as a little-endian word.
pub(crate) fn digest_u64(digest: &blake3::Hash) -> u64 {
    let [b0, b1, b2, b3, b4, b5, b6, b7, ..] = *digest.as_bytes();
    u64::from_le_bytes([b0, b1, b2, b3, b4, b5, b6, b7])
}

/// A digest's bytes eight to twelve, as a little-endian word.
pub(crate) fn digest_u32_after_u64(digest: &blake3::Hash) -> u32 {
    let [_, _, _, _, _, _, _, _, b8, b9, b10, b11, ..] = *digest.as_bytes();
    u32::from_le_bytes([b8, b9, b10, b11])
}

/// What a row aspect stores in the slot of an absent optional field (or a
/// field kept in its own aspect): a value of another kind than the field
/// declares, so no stored value of the field can be mistaken for it.
pub(crate) fn empty_slot(kind: ValueKind) -> Value {
    match kind {
        ValueKind::Bool => Value::UInt(0),
        ValueKind::Int
        | ValueKind::UInt
        | ValueKind::Float
        | ValueKind::Decimal
        | ValueKind::BigInt
        | ValueKind::Text
        | ValueKind::Bytes
        | ValueKind::Date
        | ValueKind::Timestamp
        | ValueKind::Entity
        | ValueKind::Name
        | ValueKind::Blob
        | ValueKind::Secret
        | ValueKind::Stamp => Value::Bool(false),
    }
}

/// Whether `value` in a slot declared `kind` holds a value at all.
pub(crate) fn holds(kind: ValueKind, value: &Value) -> bool {
    value.kind() == kind
}

/// The stricter of two disclosure policies.
pub(super) fn stricter(left: FieldPolicy, right: FieldPolicy) -> FieldPolicy {
    let rank = |policy| match policy {
        FieldPolicy::Open => 0,
        FieldPolicy::Sensitive => 1,
        FieldPolicy::Secret => 2,
    };
    if rank(right) > rank(left) {
        right
    } else {
        left
    }
}
