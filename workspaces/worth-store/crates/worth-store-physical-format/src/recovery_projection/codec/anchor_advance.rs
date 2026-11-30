//! The anchor advance binding and the records it releases.
use super::*;

pub(super) fn write_anchor_advance(target: &mut Vec<u8>, anchored: &PersistedRecordAnchorAdvance) {
    let advance = anchored.advance();
    target.extend_from_slice(advance.name().as_str().as_bytes());
    target.resize(
        target.len() + crate::RECORD_ANCHOR_NAME_BYTES - advance.name().as_str().len(),
        0,
    );
    target.extend_from_slice(&advance.expected_generation().to_le_bytes());
    write_record(target, advance.record());
    target.extend_from_slice(&advance.record_payload_sha256());
    target.extend_from_slice(&anchored.candidate_root_generation().to_le_bytes());
}

/// Written after the binding field, like a derived-directory retirement.
pub(super) fn write_released(target: &mut Vec<u8>, anchored: &PersistedRecordAnchorAdvance) {
    write_sequence(target, anchored.released(), |out, record| {
        write_record(out, *record)
    });
}

pub(super) fn read_anchor_advance<S: PhysicalRecoveryDecodeStorage>(
    binding: &mut Cursor<'_>,
    cursor: &mut Cursor<'_>,
    remaining_entries: &mut u64,
    storage: &mut S,
) -> Result<PersistedRecordAnchorAdvance, PhysicalRecoveryDecodeFailure<S::Denial>> {
    let malformed = || PhysicalRecoveryProjectionDenial::Malformed;
    let name_bytes = binding.take(crate::RECORD_ANCHOR_NAME_BYTES)?;
    let end = name_bytes
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(name_bytes.len());
    if name_bytes[end..].iter().any(|byte| *byte != 0) {
        return Err(malformed().into());
    }
    let name = std::str::from_utf8(&name_bytes[..end])
        .ok()
        .and_then(crate::RecordAnchorName::new)
        .ok_or_else(malformed)?;
    let expected = binding.u64()?;
    let record = read_record(binding)?;
    let digest = binding.take(32)?.try_into().map_err(|_| malformed())?;
    let advance =
        crate::RecordAnchorAdvance::new(name, expected, record, digest).ok_or_else(malformed)?;
    let candidate = binding.u64()?;
    let released = read_bounded_sequence(
        cursor,
        *remaining_entries,
        remaining_entries,
        storage,
        |bytes, _| {
            let mut item = Cursor::new(bytes);
            let record = read_record(&mut item)?;
            item.end()?;
            Ok(record)
        },
    )?;
    Ok(PersistedRecordAnchorAdvance::new(advance, candidate, released).ok_or_else(malformed)?)
}
