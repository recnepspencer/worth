pub(crate) use {sha2::Digest, sha2::Sha256};

pub(crate) use {
    crate::phase_eight_process::history::parent_oracle::in_flight::record_binding::require_bound_record,
    crate::phase_eight_process::history::parent_oracle::in_flight::record_binding::require_bound_records,
};

pub(crate) use crate::phase_eight_process::history::parent_oracle::in_flight::checkpoint_binding::scan_checkpoint_binding;

pub(crate) const WAL_HEADER_BYTES: usize = 88;
/// The CRC32C seal covers the header bytes before it, then the payload.
pub(crate) const WAL_SEAL_OFFSET: usize = 84;

/// Whether `header` carries the seal of its first 84 bytes and `payload`.
pub(crate) fn wal_seal_holds(header: &[u8], payload: &[u8]) -> bool {
    crate::phase_eight_process::history::parent_oracle::wire::checkpoint::crc32c(
        &[&header[..WAL_SEAL_OFFSET], payload].concat(),
    )
    .to_le_bytes()
        == header[WAL_SEAL_OFFSET..WAL_HEADER_BYTES]
}
pub(crate) const COMPACTION_DOMAIN: &[u8] =
    worth_store_physical_format::PHYSICAL_MUTATION_BINDING_COMPACTION_RECORD_DOMAIN;
pub(crate) const ATTEMPT_DOMAIN: &[u8] = b"store.physical.mutation-attempt-binding.v1";
pub(crate) const KEY_DOMAIN: &[u8] = b"store.physical.mutation.idempotency-key.v1";
pub(crate) const REDO_DOMAIN: &[u8] = b"store.physical.wal.canonical-redo.v3";

pub(crate) fn classify(
    files: &[(String, Vec<u8>)],
    identity: &[u8],
    payload: &[u8],
) -> Result<(bool, bool), String> {
    let mut identity_present = false;
    let mut payload_present = false;
    for (_, bytes) in files {
        let (identity, payload) = if bytes.starts_with(b"WRSTWAL1") {
            scan_wal(bytes, identity, payload)?
        } else if bytes.starts_with(b"WCP7REC\0") {
            scan_checkpoint(bytes, identity)?
        } else {
            (false, false)
        };
        identity_present |= identity;
        payload_present |= payload;
    }
    Ok((identity_present, payload_present))
}

pub(crate) fn scan_wal(
    bytes: &[u8],
    identity: &[u8],
    payload: &[u8],
) -> Result<(bool, bool), String> {
    let mut offset = 0;
    let mut found_identity = false;
    let mut found_payload = false;
    while offset < bytes.len() {
        let header = bytes
            .get(offset..offset + WAL_HEADER_BYTES)
            .ok_or_else(|| "semantic WAL oracle found a truncated header".to_owned())?;
        if &header[..8] != b"WRSTWAL1" || read_u16(header, 8) != Some(1) {
            return Err("semantic WAL oracle found an invalid frame header".to_owned());
        }
        let payload_bytes = read_u64(header, 44)
            .and_then(|value| usize::try_from(value).ok())
            .ok_or_else(|| "semantic WAL oracle found an invalid payload length".to_owned())?;
        let total = WAL_HEADER_BYTES
            .checked_add(payload_bytes)
            .ok_or_else(|| "semantic WAL oracle frame length overflowed".to_owned())?;
        let frame = bytes
            .get(offset..offset + total)
            .ok_or_else(|| "semantic WAL oracle found a truncated frame".to_owned())?;
        let frame_payload = &frame[WAL_HEADER_BYTES..];
        if !wal_seal_holds(header, frame_payload) {
            return Err("semantic WAL oracle rejected a frame checksum".to_owned());
        }
        let (binding, remaining) = take_field(frame_payload)?;
        let (redo, remaining) = take_field(remaining)?;
        if !remaining.is_empty() {
            return Err("semantic WAL oracle found trailing member payload".to_owned());
        }
        let bound = binding_matches(binding, identity, Some(redo));
        found_identity |= bound;
        found_payload |= bound && canonical_redo_payload_matches(redo, payload);
        offset += total;
    }
    Ok((found_identity, found_payload))
}

pub(crate) fn canonical_redo_payload_matches(redo: &[u8], payload: &[u8]) -> bool {
    let mut cursor = crate::history::parent_oracle::in_flight::Cursor::new(redo);
    if cursor.field() != Some(REDO_DOMAIN)
        || cursor.u64() != Some(1)
        || cursor.u32() != Some(0)
        || cursor.u64().is_none_or(|sequence| sequence == 0)
    {
        return false;
    }
    let Some(target_count) = cursor.u64().filter(|count| *count > 0) else {
        return false;
    };
    for _ in 0..target_count {
        if cursor.field().is_none_or(|target| target.is_empty()) {
            return false;
        }
        let Some((digest, remaining)) = cursor.remaining.split_at_checked(32) else {
            return false;
        };
        if digest.iter().all(|byte| *byte == 0) {
            return false;
        }
        cursor.remaining = remaining;
    }
    cursor.field() == Some(payload)
        && cursor
            .field()
            .is_some_and(|projection| !projection.is_empty())
        && cursor.is_empty()
}

pub(crate) fn scan_checkpoint(bytes: &[u8], identity: &[u8]) -> Result<(bool, bool), String> {
    let found_identity = crate::phase_eight_process::history::parent_oracle::in_flight::checkpoint_binding::scan_identity(bytes, identity)?;
    Ok((found_identity, false))
}

pub(crate) fn binding_record_matches(bytes: &[u8], identity: &[u8]) -> bool {
    let mut cursor = crate::history::parent_oracle::in_flight::Cursor::new(bytes);
    if cursor.field() != Some(COMPACTION_DOMAIN) {
        return false;
    }
    match cursor.byte() {
        Some(1..=3) => basis_matches(&mut cursor, identity),
        Some(4) => cursor
            .field()
            .is_some_and(|binding| binding_matches(binding, identity, None)),
        _ => false,
    }
}

pub(crate) fn binding_matches(bytes: &[u8], identity: &[u8], redo: Option<&[u8]>) -> bool {
    binding_redo_digest(bytes, identity, redo).is_some()
}

pub(crate) fn binding_redo_digest(
    bytes: &[u8],
    identity: &[u8],
    redo: Option<&[u8]>,
) -> Option<[u8; 32]> {
    let mut cursor = crate::history::parent_oracle::in_flight::Cursor::new(bytes);
    if cursor.field() != Some(ATTEMPT_DOMAIN) || cursor.field() != Some(identity) {
        return None;
    }
    let store = cursor.array_field(16)?;
    let policy = cursor.array_field(32)?;
    let issuance = cursor.u64()?;
    let expiry = cursor.u64()?;
    let material = cursor.array_field(32)?;
    let fingerprint = cursor.array_field(32)?;
    let mutation_store = cursor.array_field(16)?;
    let runtime = cursor.u64()?;
    let lifecycle = cursor.u64()?;
    let operation = cursor.u64()?;
    if store == [0; 16]
        || policy == [0; 32]
        || material == [0; 32]
        || fingerprint == [0; 32]
        || mutation_store != store
        || issuance >= expiry
        || runtime == 0
        || lifecycle == 0
        || operation == 0
    {
        return None;
    }
    let mut key = sha2::Sha256::new();
    write_field(&mut key, KEY_DOMAIN);
    key.update(store);
    key.update(policy);
    key.update(issuance.to_le_bytes());
    key.update(expiry.to_le_bytes());
    key.update(material);
    if key.finalize()[..] != identity[..] {
        return None;
    }
    if cursor.array_field(32).is_none()
        || cursor.u32().is_none()
        || cursor.u32().is_none()
        || cursor.array_field(32).is_none()
        || cursor.array_field(32).is_none()
    {
        return None;
    }
    let start = cursor.u64()?;
    let end = cursor.u64()?;
    let redo_digest = cursor.array_field(32)?;
    if !cursor.is_empty() || start >= end {
        return None;
    }
    if let Some(redo) = redo
        && sha2::Sha256::digest(redo)[..] != redo_digest[..]
    {
        return None;
    }
    redo_digest.try_into().ok()
}

pub(crate) fn basis_matches(cursor: &mut Cursor<'_>, identity: &[u8]) -> bool {
    let Some(encoded_identity) = cursor.field() else {
        return false;
    };
    if encoded_identity != identity {
        return false;
    }
    let Some(store) = cursor.array_field(16) else {
        return false;
    };
    let Some(policy) = cursor.array_field(32) else {
        return false;
    };
    let Some(issuance) = cursor.u64() else {
        return false;
    };
    let Some(expiry) = cursor.u64() else {
        return false;
    };
    let Some(material) = cursor.array_field(32) else {
        return false;
    };
    let Some(fingerprint) = cursor.array_field(32) else {
        return false;
    };
    let Some(mutation_store) = cursor.array_field(16) else {
        return false;
    };
    let Some(runtime) = cursor.u64() else {
        return false;
    };
    let Some(lifecycle) = cursor.u64() else {
        return false;
    };
    let Some(operation) = cursor.u64() else {
        return false;
    };
    let mut key = sha2::Sha256::new();
    write_field(&mut key, KEY_DOMAIN);
    key.update(store);
    key.update(policy);
    key.update(issuance.to_le_bytes());
    key.update(expiry.to_le_bytes());
    key.update(material);
    key.finalize()[..] == identity[..]
        && store != [0; 16]
        && policy != [0; 32]
        && fingerprint != [0; 32]
        && mutation_store == store
        && issuance < expiry
        && runtime != 0
        && lifecycle != 0
        && operation != 0
}

pub(crate) struct Cursor<'bytes> {
    pub(crate) remaining: &'bytes [u8],
}

impl<'bytes> Cursor<'bytes> {
    pub(crate) const fn new(bytes: &'bytes [u8]) -> Self {
        Self { remaining: bytes }
    }

    pub(crate) fn field(&mut self) -> Option<&'bytes [u8]> {
        let length = usize::try_from(self.u64()?).ok()?;
        let (field, remaining) = self.remaining.split_at_checked(length)?;
        self.remaining = remaining;
        Some(field)
    }

    pub(crate) fn array_field(&mut self, expected: usize) -> Option<&'bytes [u8]> {
        let field = self.field()?;
        (field.len() == expected).then_some(field)
    }

    pub(crate) fn u32(&mut self) -> Option<u32> {
        let (value, remaining) = self.remaining.split_at_checked(4)?;
        self.remaining = remaining;
        Some(u32::from_le_bytes(value.try_into().ok()?))
    }

    pub(crate) fn u64(&mut self) -> Option<u64> {
        let (value, remaining) = self.remaining.split_at_checked(8)?;
        self.remaining = remaining;
        Some(u64::from_le_bytes(value.try_into().ok()?))
    }

    pub(crate) fn byte(&mut self) -> Option<u8> {
        let (value, remaining) = self.remaining.split_at_checked(1)?;
        self.remaining = remaining;
        value.first().copied()
    }

    pub(crate) const fn is_empty(&self) -> bool {
        self.remaining.is_empty()
    }
}

pub(crate) fn take_field(bytes: &[u8]) -> Result<(&[u8], &[u8]), String> {
    let length = read_u64(bytes, 0)
        .and_then(|value| usize::try_from(value).ok())
        .ok_or_else(|| "semantic WAL oracle found an invalid field length".to_owned())?;
    let end = 8_usize
        .checked_add(length)
        .ok_or_else(|| "semantic WAL oracle field length overflowed".to_owned())?;
    let field = bytes
        .get(8..end)
        .ok_or_else(|| "semantic WAL oracle found a truncated field".to_owned())?;
    Ok((field, &bytes[end..]))
}

pub(crate) fn write_field(digest: &mut Sha256, bytes: &[u8]) {
    digest.update((bytes.len() as u64).to_le_bytes());
    digest.update(bytes);
}

pub(crate) fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    bytes
        .get(offset..offset + 2)?
        .try_into()
        .ok()
        .map(u16::from_le_bytes)
}

pub(crate) fn read_u64(bytes: &[u8], offset: usize) -> Option<u64> {
    bytes
        .get(offset..offset + 8)?
        .try_into()
        .ok()
        .map(u64::from_le_bytes)
}
