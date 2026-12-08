//! How a shown record, value and cursor are rendered: never an identity.
//!
//! Keyless handles are authenticated with a secret drawn once per Home
//! incarnation, so a handle names a record of the Home that issued it alone:
//! two Homes, or a Home reopened, never issue the same handle. Cursors are
//! authenticated with a secret drawn once per process and carry no record, so
//! paired Homes issue a principal the same cursors. Neither can be forged, nor
//! read back into a coordinate.

use std::hash::BuildHasher;
use std::sync::OnceLock;

use worth_foundational::facade::InternedString;
use worth_query_execution::facade::application_home_integration::{
    WorthQueryInspectedKey, WorthQueryInspectedTarget, WorthQueryInspectedValue,
};
use worth_query_execution::facade::branch_merge::AspectValue;

use super::{DynamicFieldValue, InspectCursor, InspectDenial};
use crate::shared_access::{constant_time_eq_32, hmac_sha256};

const HANDLE_DOMAIN: &[u8] = b"worth.query.inspect.handle.v1\0";
const CURSOR_DOMAIN: &[u8] = b"worth.query.inspect.cursor.v1\0";
const CURSOR_VERSION: u8 = 1;

/// A record's key as shown: its unique key, or an opaque handle sealed with
/// `home`, the issuing Home incarnation's secret.
pub(super) fn key_text(
    home: &[u8; 32],
    schema: &[u8; 32],
    entity: &str,
    key: &WorthQueryInspectedKey,
) -> String {
    match key {
        WorthQueryInspectedKey::Unique(value) => scalar_text(value),
        WorthQueryInspectedKey::Keyless(coordinate) => {
            let mac = mac(
                home,
                HANDLE_DOMAIN,
                &[schema, entity.as_bytes(), coordinate],
            );
            format!("#{}", hex(&mac[..16]))
        }
    }
}

/// A shown value. A reference becomes its target's key through `name`.
pub(super) fn field_value(
    value: &WorthQueryInspectedValue,
    name: impl FnOnce(&WorthQueryInspectedTarget) -> Option<String>,
) -> DynamicFieldValue {
    match value {
        WorthQueryInspectedValue::Reference(target) => {
            DynamicFieldValue::EntityRef(target.as_ref().and_then(name))
        }
        WorthQueryInspectedValue::Scalar(value) => scalar(value),
        WorthQueryInspectedValue::Secret(summary) => DynamicFieldValue::Secret(summary.clone()),
    }
}

fn scalar(value: &AspectValue) -> DynamicFieldValue {
    use DynamicFieldValue as V;
    match value {
        AspectValue::Null => V::Null,
        AspectValue::Bool(value) => V::Bool(*value),
        AspectValue::Int8(value) => V::I64(i64::from(*value)),
        AspectValue::Int16(value) => V::I64(i64::from(*value)),
        AspectValue::Int32(value) => V::I64(i64::from(*value)),
        AspectValue::Int64(value) => V::I64(*value),
        AspectValue::UInt8(value) => V::U64(u64::from(*value)),
        AspectValue::UInt16(value) => V::U64(u64::from(*value)),
        AspectValue::UInt32(value) => V::U64(u64::from(*value)),
        AspectValue::UInt64(value) => V::U64(*value),
        AspectValue::Float32(value) => V::F64Bits(f64::from(value.as_f32()).to_bits()),
        AspectValue::Float64(value) => V::F64Bits(value.bits()),
        AspectValue::String(text) => V::Text(text_of(text)),
        AspectValue::InlineBytes(bytes) => V::BytesLen(bytes.as_bytes().len()),
        // A reference the inspection did not resolve names nothing.
        AspectValue::EntityRef(_) => V::EntityRef(None),
        other => V::Formatted(scalar_text(other)),
    }
}

/// The canonical text of a key or scalar.
fn scalar_text(value: &AspectValue) -> String {
    match value {
        AspectValue::String(text) => text_of(text),
        AspectValue::Int8(value) => value.to_string(),
        AspectValue::Int16(value) => value.to_string(),
        AspectValue::Int32(value) => value.to_string(),
        AspectValue::Int64(value) => value.to_string(),
        AspectValue::UInt8(value) => value.to_string(),
        AspectValue::UInt16(value) => value.to_string(),
        AspectValue::UInt32(value) => value.to_string(),
        AspectValue::UInt64(value) => value.to_string(),
        AspectValue::Bool(value) => value.to_string(),
        AspectValue::Uuid(bytes) => hex(bytes),
        AspectValue::Date(date) => date.to_string(),
        AspectValue::Timestamp(at) => at.to_string(),
        // Never reached for a key: the inspection names no record by reference.
        AspectValue::EntityRef(_) => String::new(),
        other => format!("{other:?}"),
    }
}

fn text_of(text: &InternedString) -> String {
    match text {
        InternedString::Raw(text) => text.clone(),
        InternedString::Stored(text) => text.as_str().to_owned(),
        InternedString::Symbol(symbol) => format!("{symbol:?}"),
    }
}

/// A cursor continuing after `key`, of `entity` under `schema`.
pub(super) fn seal_cursor(schema: &[u8; 32], entity: &str, key: &str) -> InspectCursor {
    let mut bytes = cursor_body(schema, entity, key);
    let tag = mac(process_secret(), CURSOR_DOMAIN, &[&bytes]);
    bytes.extend_from_slice(&tag);
    InspectCursor(bytes)
}

/// The key `cursor` continues after, where it was sealed for `entity` under
/// `schema` by this process and not altered since.
pub(super) fn open_cursor(
    cursor: &InspectCursor,
    schema: &[u8; 32],
    entity: &str,
) -> Result<String, InspectDenial> {
    let bytes = cursor.as_bytes();
    let (body, tag) = bytes
        .split_last_chunk::<32>()
        .ok_or(InspectDenial::InvalidCursor)?;
    if !constant_time_eq_32(&mac(process_secret(), CURSOR_DOMAIN, &[body]), tag) {
        return Err(InspectDenial::InvalidCursor);
    }
    let prefix = cursor_body(schema, entity, "");
    let fixed = prefix.len() - 4;
    if body.len() < prefix.len() || body[..fixed] != prefix[..fixed] {
        return Err(InspectDenial::InvalidCursor);
    }
    let key = &body[prefix.len()..];
    let length = u32::from_le_bytes(body[fixed..prefix.len()].try_into().unwrap_or_default());
    if usize::try_from(length).ok() != Some(key.len()) {
        return Err(InspectDenial::InvalidCursor);
    }
    String::from_utf8(key.to_vec()).map_err(|_| InspectDenial::InvalidCursor)
}

fn cursor_body(schema: &[u8; 32], entity: &str, key: &str) -> Vec<u8> {
    let mut body = Vec::with_capacity(1 + 32 + 8 + entity.len() + key.len());
    body.push(CURSOR_VERSION);
    body.extend_from_slice(schema);
    body.extend_from_slice(&length(entity.as_bytes()));
    body.extend_from_slice(entity.as_bytes());
    body.extend_from_slice(&length(key.as_bytes()));
    body.extend_from_slice(key.as_bytes());
    body
}

fn length(part: &[u8]) -> [u8; 4] {
    u32::try_from(part.len()).unwrap_or(u32::MAX).to_le_bytes()
}

/// Each part's length precedes it, so no two lists of parts share a message.
fn mac(secret: &[u8; 32], domain: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut message = domain.to_vec();
    for part in parts {
        message.extend_from_slice(&(part.len() as u64).to_le_bytes());
        message.extend_from_slice(part);
    }
    hmac_sha256(secret, &message)
}

/// The secret cursors are sealed with, drawn once per process.
fn process_secret() -> &'static [u8; 32] {
    static SECRET: OnceLock<[u8; 32]> = OnceLock::new();
    SECRET.get_or_init(draw_secret)
}

/// A fresh secret, drawn from the process's randomly seeded hashers.
pub(crate) fn draw_secret() -> [u8; 32] {
    let mut secret = [0; 32];
    for (index, chunk) in secret.as_chunks_mut::<8>().0.iter_mut().enumerate() {
        let state = std::collections::hash_map::RandomState::new();
        let seed = state.hash_one(("worth.query.inspect.secret", index));
        chunk.copy_from_slice(&seed.to_le_bytes());
    }
    secret
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}
