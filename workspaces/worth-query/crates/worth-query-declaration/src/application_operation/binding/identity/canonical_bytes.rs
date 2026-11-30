//! The canonical bytes themselves, for a key that must never collide.

use super::{encoder, rejected};
use crate::application_schema::ApplicationValueEncodeDenial;
use crate::portable_identity::WorthQueryPortableTypeIdentity;
use serde::Serialize;

/// The bytes the canonical identities hash, unhashed: equal exactly when the
/// values are. Complexity: O(encoded bytes).
pub fn application_canonical_value_bytes<T: Serialize + ?Sized>(
    value: &T,
) -> Result<Vec<u8>, ApplicationValueEncodeDenial> {
    let mut bytes = Vec::new();
    encoder::encode_into(&mut bytes, value).map_err(|_| {
        rejected(WorthQueryPortableTypeIdentity::declared(
            "worth-query.canonical-value-bytes.v1",
        ))
    })?;
    Ok(bytes)
}
