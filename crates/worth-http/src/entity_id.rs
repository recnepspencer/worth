//! Entity ids have the same spelling in rows, live frames and problems.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use worth_query_decl::EntityId;

pub(crate) fn id(entity: EntityId) -> String {
    URL_SAFE_NO_PAD.encode(entity.to_le_bytes())
}

pub(crate) fn decode_id(text: &str) -> Option<EntityId> {
    let bytes = URL_SAFE_NO_PAD.decode(text).ok()?;
    let raw: [u8; 16] = bytes.try_into().ok()?;
    Some(EntityId::from_le_bytes(raw))
}
