//! The anchor advances binding and the records they release.
//!
//! Tag 11 carries one or more advances in a single root step. The retired
//! single-advance tag 10 is no longer written and decodes as malformed.
use super::*;

pub(super) fn write_anchor_advances(
    target: &mut Vec<u8>,
    anchored: &PersistedRecordAnchorAdvances,
) {
    target.extend_from_slice(&anchored.candidate_root_generation().to_le_bytes());
    target.push(anchored.advances().len() as u8);
    for advance in anchored.advances() {
        target.extend_from_slice(advance.name().as_str().as_bytes());
        target.resize(
            target.len() + crate::RECORD_ANCHOR_NAME_BYTES - advance.name().as_str().len(),
            0,
        );
        target.extend_from_slice(&advance.expected_generation().to_le_bytes());
        target.extend_from_slice(&advance.next_generation().to_le_bytes());
        write_record(target, advance.record());
        target.extend_from_slice(&advance.record_payload_sha256());
    }
}

/// Written after the binding field, like a derived-directory retirement.
pub(super) fn write_released(target: &mut Vec<u8>, anchored: &PersistedRecordAnchorAdvances) {
    write_sequence(target, anchored.released(), |out, record| {
        write_record(out, *record)
    });
}

pub(super) fn read_anchor_advances<S: PhysicalRecoveryDecodeStorage>(
    binding: &mut Cursor<'_>,
    cursor: &mut Cursor<'_>,
    remaining_entries: &mut u64,
    storage: &mut S,
) -> Result<PersistedRecordAnchorAdvances, PhysicalRecoveryDecodeFailure<S::Denial>> {
    let malformed = || PhysicalRecoveryProjectionDenial::Malformed;
    let candidate = binding.u64()?;
    let count = usize::from(binding.take(1)?[0]);
    if count == 0 || count > crate::MAXIMUM_BATCH_RECORD_ANCHOR_ADVANCES {
        return Err(malformed().into());
    }
    let count_u64 = count as u64;
    if count_u64 > *remaining_entries {
        return Err(PhysicalRecoveryProjectionDenial::EntryLimit.into());
    }
    *remaining_entries -= count_u64;
    let mut advances = decode_storage::reserve_vec(count, storage)?;
    for _ in 0..count {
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
        let next = binding.u64()?;
        let record = read_record(binding)?;
        let digest = binding.take(32)?.try_into().map_err(|_| malformed())?;
        let advance = crate::RecordAnchorAdvance::spanning(name, expected, next, record, digest)
            .ok_or_else(malformed)?;
        // Canonical order: names strictly ascending, exactly as written.
        if advances
            .last()
            .is_some_and(|prior: &crate::RecordAnchorAdvance| prior.name() >= advance.name())
        {
            return Err(malformed().into());
        }
        advances.push(advance);
    }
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
    Ok(PersistedRecordAnchorAdvances::new(advances, candidate, released).ok_or_else(malformed)?)
}
