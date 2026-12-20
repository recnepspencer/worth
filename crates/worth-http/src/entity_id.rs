//! Entity ids have the same spelling in rows, live frames and problems.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use worth_query_host::EntityId;

pub(crate) fn id(entity: EntityId) -> String {
    URL_SAFE_NO_PAD.encode(entity.to_le_bytes())
}
