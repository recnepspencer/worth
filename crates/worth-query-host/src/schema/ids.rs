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
    hash.update(&(index as u64).to_le_bytes());
    let bytes = hash.finalize();
    let raw = u32::from_le_bytes(bytes.as_bytes()[..4].try_into().expect("four bytes"));
    SchemaAspectId::new(raw.max(1))
}

/// A 32-bit identity for a declared name in `space`.
pub(crate) fn name_id(space: &str, name: &str) -> u32 {
    let mut hash = blake3::Hasher::new();
    hash.update(b"worth.host.name\0");
    hash.update(space.as_bytes());
    hash.update(b"\0");
    hash.update(name.as_bytes());
    let bytes = hash.finalize();
    u32::from_le_bytes(bytes.as_bytes()[..4].try_into().expect("four bytes")).max(1)
}

/// What a row aspect stores in the slot of an absent optional field (or a
/// field kept in its own aspect): a value of another kind than the field
/// declares, so no stored value of the field can be mistaken for it.
pub(crate) fn empty_slot(kind: ValueKind) -> Value {
    match kind {
        ValueKind::Bool => Value::UInt(0),
        _ => Value::Bool(false),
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
