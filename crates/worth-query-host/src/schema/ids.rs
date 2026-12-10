//! Stable identities the lowering derives from declared names: aspect ids,
//! relation kinds and naming-scheme ids, plus the empty-slot marker a row
//! aspect stores for an absent optional field.

use worth_authz::{AbilityId, FieldPolicy};

use crate::kernel::{self, Disclosure, Feed};
use worth_id::{derive, usize_to_u64, Domain, SchemaAspectId};
use worth_value::{Value, ValueKind};

/// The aspect `role` of row `name`: derived from names only, so renaming a
/// Rust type never moves stored rows. Zero is reserved for presence.
pub(crate) fn aspect_id(name: &str, role: &str, index: usize) -> SchemaAspectId {
    let index = usize_to_u64(index).to_le_bytes();
    let digest = derive(Domain::Aspect, &[name.as_bytes(), role.as_bytes(), &index]);
    SchemaAspectId::new(digest_u32(&digest).max(1))
}

/// A 32-bit identity for a declared name in `space`.
pub(crate) fn name_id(space: &str, name: &str) -> u32 {
    digest_u32(&derive(Domain::Name, &[space.as_bytes(), name.as_bytes()])).max(1)
}

/// A digest's first four bytes, as a little-endian word.
pub(crate) fn digest_u32(digest: &[u8; 32]) -> u32 {
    let [b0, b1, b2, b3, ..] = *digest;
    u32::from_le_bytes([b0, b1, b2, b3])
}

/// A digest's first eight bytes, as a little-endian word.
pub(crate) fn digest_u64(digest: &[u8; 32]) -> u64 {
    let [b0, b1, b2, b3, b4, b5, b6, b7, ..] = *digest;
    u64::from_le_bytes([b0, b1, b2, b3, b4, b5, b6, b7])
}

/// A digest's bytes eight to twelve, as a little-endian word.
pub(crate) fn digest_u32_after_u64(digest: &[u8; 32]) -> u32 {
    let [_, _, _, _, _, _, _, _, b8, b9, b10, b11, ..] = *digest;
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

/// What an output read from fields of `policies` discloses: the strictest
/// of them, or open when there are none; `None` when two gate it
/// differently (a sensitive field beside a capability field, or two
/// capabilities), since no one policy would disclose both.
pub(crate) fn strictest(policies: impl IntoIterator<Item = FieldPolicy>) -> Option<FieldPolicy> {
    policy_of(folded(policies))
}

/// What a derived output fed by fields of `policies` discloses, or `None`
/// when a secret feeds it or its sources are gated differently.
pub(crate) fn fed(policies: impl IntoIterator<Item = FieldPolicy>) -> Option<FieldPolicy> {
    match kernel::feed(folded(policies)) {
        Feed::Admit(policy) => policy_of(policy),
        Feed::Refuse => None,
    }
}

fn folded(policies: impl IntoIterator<Item = FieldPolicy>) -> Disclosure {
    let policies: Vec<Disclosure> = (policies.into_iter())
        .map(|policy| match policy {
            FieldPolicy::Open => Disclosure::Open,
            FieldPolicy::Sensitive => Disclosure::Sensitive,
            FieldPolicy::Capability(gate) => Disclosure::Capability(gate.get()),
            FieldPolicy::Secret => Disclosure::Secret,
        })
        .collect();
    kernel::strictest(&policies)
}

fn policy_of(policy: Disclosure) -> Option<FieldPolicy> {
    match policy {
        Disclosure::Open => Some(FieldPolicy::Open),
        Disclosure::Sensitive => Some(FieldPolicy::Sensitive),
        Disclosure::Capability(gate) => AbilityId::new(gate).map(FieldPolicy::Capability),
        Disclosure::Secret => Some(FieldPolicy::Secret),
        Disclosure::Conflicted => None,
    }
}
