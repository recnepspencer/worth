//! Physical framing for large WAL payloads. Keep the column fingerprint and
//! clock at their ordinary offsets. The next byte is either a RootDelta tag
//! (0 or 1) or the packed format version. The column itself is unchanged.
//! Bound scratch space per block and admit the logical length before expansion.
use super::{LoggedDelta, PreparedLog};
use lz4_flex::block::{compress, decompress_into};
use worth_id::{u32_to_usize, usize_to_u64};
use worth_value::{decode_admitted, DecodeBudget, Error, WorthBinaryValue};

const HEADER: usize = 16;
const PACKED: u8 = 2;
const BLOCK: usize = 1 << 20;
const MAX_EXPANSION: usize = 256;

fn invalid() -> Error {
    Error::NonCanonical {
        reason: "packed WAL block",
    }
}

impl PreparedLog {
    /// Pack after admission of the complete logical record and before the
    /// writer stamps its clock. An incompressible record stays byte-identical.
    pub fn pack(self) -> Result<Self, Error> {
        let Some((header, body)) = self.0.split_first_chunk::<HEADER>() else {
            return Err(invalid());
        };
        if body.len() < BLOCK
            || usize_to_u64(self.0.len()) > worth_store::MAX_PROTOCOL_COMMIT_BYTES
            || body.first() == Some(&PACKED)
        {
            return Ok(self);
        }
        let mut packed = header.to_vec();
        packed.push(PACKED);
        put_length(&mut packed, body.len())?;
        for raw in body.chunks(BLOCK) {
            let first = compress(raw);
            let first = if first.len() < raw.len() {
                first.as_slice()
            } else {
                raw
            };
            // The first pass exposes repeated sequences of match offsets
            // among similar rows. Keep a second pass only when it pays.
            let second = (first.len() < raw.len()).then(|| compress(first));
            let stored = second
                .as_deref()
                .filter(|v| {
                    v.len() < first.len() && v.len().saturating_mul(MAX_EXPANSION) >= raw.len()
                })
                .unwrap_or(first);
            put_length(&mut packed, first.len())?;
            put_length(&mut packed, stored.len())?;
            packed.extend_from_slice(stored);
        }
        if packed.len() < self.0.len() {
            Ok(Self(packed))
        } else {
            Ok(self)
        }
    }
}

fn put_length(out: &mut Vec<u8>, length: usize) -> Result<(), Error> {
    out.extend_from_slice(&u32::try_from(length).map_err(|_| invalid())?.to_le_bytes());
    Ok(())
}

fn length(input: &mut &[u8]) -> Result<usize, Error> {
    let (bytes, rest) = input.split_first_chunk::<4>().ok_or_else(invalid)?;
    *input = rest;
    Ok(u32_to_usize(u32::from_le_bytes(*bytes)))
}

fn expand(input: &[u8], size: usize) -> Result<Vec<u8>, Error> {
    let mut bytes = vec![0; size];
    if decompress_into(input, &mut bytes).map_err(|_| invalid())? != size {
        return Err(invalid());
    }
    Ok(bytes)
}

impl LoggedDelta {
    /// Recover one store payload. Both layouts go through the same canonical
    /// column decoder and spend its full depth, byte and collection budgets.
    pub fn from_record(bytes: &[u8]) -> Result<Self, Error> {
        let Some((header, [PACKED, input @ ..])) = bytes.split_first_chunk::<HEADER>() else {
            return decode_admitted(bytes, DecodeBudget::STORED);
        };
        let mut input = input;
        let size = length(&mut input)?;
        let total = size.checked_add(HEADER).ok_or_else(invalid)?;
        if !header.starts_with(&Self::FINGERPRINT.wire_tag().to_le_bytes())
            || size < BLOCK
            || bytes.len() >= total
            || usize_to_u64(total) > worth_store::MAX_PROTOCOL_COMMIT_BYTES
            || size > input.len().saturating_mul(MAX_EXPANSION)
        {
            return Err(invalid());
        }
        let mut raw = header.to_vec();
        while raw.len() < total {
            let n = (total - raw.len()).min(BLOCK);
            let first = length(&mut input)?;
            let stored = length(&mut input)?;
            if stored == 0
                || stored > first
                || first > n
                || (first == n && stored != n)
                || n > stored.saturating_mul(MAX_EXPANSION)
            {
                return Err(invalid());
            }
            let (data, rest) = input.split_at_checked(stored).ok_or_else(invalid)?;
            input = rest;
            if first == n {
                raw.extend_from_slice(data);
            } else {
                let unpacked;
                let block = if stored < first {
                    unpacked = expand(data, first)?;
                    unpacked.as_slice()
                } else {
                    data
                };
                raw.extend_from_slice(&expand(block, n)?);
            }
        }
        if !input.is_empty() {
            return Err(invalid());
        }
        decode_admitted(&raw, DecodeBudget::STORED)
    }
}
