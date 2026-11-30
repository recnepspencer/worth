//! The fixed owner bytes recorded with each durable frontier pin.
use worth_foundational::facade::HomeIncarnation;
use worth_runtime_world::facade::PinScope;

const MAGIC: &[u8; 8] = b"WHFRPIN1";
const ENCODED_BYTES: usize = MAGIC.len() + 8 + 32 + 8;

pub(super) struct RecordedFrontierPin {
    pub(super) incarnation: HomeIncarnation,
    pub(super) program_digest: [u8; 32],
    pub(super) scope: PinScope,
}

pub(super) fn encode(
    incarnation: HomeIncarnation,
    program_digest: [u8; 32],
    scope: PinScope,
) -> [u8; ENCODED_BYTES] {
    let mut bytes = [0; ENCODED_BYTES];
    bytes[..8].copy_from_slice(MAGIC);
    bytes[8..16].copy_from_slice(&incarnation.get().to_le_bytes());
    bytes[16..48].copy_from_slice(&program_digest);
    bytes[48..].copy_from_slice(&scope.get().to_le_bytes());
    bytes
}

pub(super) fn decode(bytes: &[u8]) -> Option<RecordedFrontierPin> {
    if bytes.len() != ENCODED_BYTES {
        return None;
    }
    let fields = bytes.strip_prefix(MAGIC)?;
    Some(RecordedFrontierPin {
        incarnation: HomeIncarnation::from_recorded(u64::from_le_bytes(
            fields[..8].try_into().ok()?,
        ))?,
        program_digest: fields[8..40].try_into().ok()?,
        scope: PinScope::new(u64::from_le_bytes(fields[40..].try_into().ok()?)),
    })
}
