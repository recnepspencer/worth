//! Stable identities the lowering derives from declared names: aspect ids,
//! relation kinds and naming-scheme ids, plus the empty-slot marker a row
//! aspect stores for an absent optional field.

use worth_id::{derive, usize_to_u64, Domain, SchemaAspectId};
use worth_query_decl::FieldDecl;
use worth_value::{Value, ValueKind};

/// The aspect `role` of row `name`: derived from names only, so renaming a
/// Rust type never moves stored rows. Zero is reserved for presence.
pub(crate) fn aspect_id(name: &str, role: &str, index: usize) -> SchemaAspectId {
    let index = usize_to_u64(index).to_le_bytes();
    let digest = derive(Domain::Aspect, &[name.as_bytes(), role.as_bytes(), &index]);
    SchemaAspectId::new(digest_u32(&digest).max(1))
}

/// The aspect of field `field` of entity (or relation) `owner`: derived
/// from the names and the field's value kind alone, so renaming a Rust
/// type never moves stored rows, and retyping a field starts a new aspect.
pub(crate) fn field_aspect_id(owner: &str, field: &FieldDecl) -> SchemaAspectId {
    let kind = [field.shape().kind().wire_tag()];
    let parts: [&[u8]; 4] = [owner.as_bytes(), b"field", field.name().as_bytes(), &kind];
    SchemaAspectId::new(digest_u32(&derive(Domain::Aspect, &parts)).max(1))
}

/// A digest's first four bytes, as a little-endian word.
fn digest_u32(digest: &[u8; 32]) -> u32 {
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

/// Bind the ordered graph routes as part of the installed declarations.
/// Existing programs without graph families retain their original binding.
pub(super) fn graph_binding(program: &worth_query_decl::ProgramDecl) -> Option<[u8; 32]> {
    let mut binding = None;
    for action in program.parts().actions {
        let Some((subject, via)) = action.merge_graph() else {
            continue;
        };
        let mut hash = binding
            .unwrap_or_else(|| worth_id::Derivation::new(Domain::Declarations))
            .framed(action.name().as_bytes())
            .fixed(&action.version().to_le_bytes())
            .framed(subject.as_bytes())
            .u64(usize_to_u64(via.len()));
        for field in via {
            hash = hash
                .framed(field.row().as_bytes())
                .u64(usize_to_u64(field.index()));
        }
        hash = hash.u64(usize_to_u64(action.written().len()));
        for output in action.written() {
            hash = hash.framed(output.row().as_bytes());
        }
        binding = Some(hash);
    }
    binding.map(worth_id::Derivation::finish)
}
