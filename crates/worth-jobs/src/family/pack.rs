//! Packed v1 is transport only. All integers are little endian. A magic and
//! count precede fixed-width (key, offset, length, SHA-256) entries. Offsets
//! start at zero in the following payload. No padding or compression.
use crate::{kernel, Error};
use crate::{FamilyLimits, PartIdentity};
use aws_lc_rs::digest::{digest, SHA256};

const MAGIC: [u8; 4] = *b"WFP\x01";
const ENTRY: usize = 56;

pub(crate) fn content(bytes: &[u8]) -> Result<[u8; 32], Error> {
    digest(&SHA256, bytes)
        .as_ref()
        .try_into()
        .map_err(|_| Error::Corrupt)
}

fn size(n: usize) -> Result<u64, Error> {
    u64::try_from(n).map_err(|_| Error::FamilyTooLarge)
}

/// Frame a single upload for a job with packed output enabled. Keys must be
/// strictly increasing within a pack. The host checks the union at admission.
pub fn pack_v1(parts: &[(u64, &[u8])]) -> Result<Vec<u8>, Error> {
    encode_pack(parts.iter().copied().map(Ok))
}

type EncodedPart = (u64, Vec<u8>);

/// Largest prefix fitting the declared wire budget, including the directory.
pub(crate) fn pack_prefix(
    parts: &[EncodedPart],
    limit: usize,
) -> Result<(Vec<u8>, &[EncodedPart]), Error> {
    let ceiling = size(limit)?;
    let mut wire = MAGIC.len() + size_of::<u32>();
    let mut count = 0;
    for (_, bytes) in parts {
        wire = wire.saturating_add(ENTRY).saturating_add(bytes.len());
        if !kernel::pack_fits(size(wire)?, ceiling, count + 1) {
            break;
        }
        count += 1;
    }
    let count = usize::try_from(count).map_err(|_| Error::FamilyTooLarge)?;
    if count == 0 {
        return Err(Error::FamilyTooLarge);
    }
    let (pack, tail) = parts.split_at_checked(count).ok_or(Error::PartsMismatch)?;
    Ok((
        encode_pack(pack.iter().map(|(key, bytes)| Ok((*key, bytes))))?,
        tail,
    ))
}

/// Check the directory and cumulative budget as each body becomes available.
pub(crate) fn encode_pack<B: AsRef<[u8]>>(
    parts: impl ExactSizeIterator<Item = Result<(u64, B), Error>>,
) -> Result<Vec<u8>, Error> {
    let count = u32::try_from(parts.len()).map_err(|_| Error::FamilyTooLarge)?;
    if !kernel::pack_fits(0, 0, count) {
        return Err(Error::FamilyTooLarge);
    }
    let mut out = MAGIC.to_vec();
    out.extend(count.to_le_bytes());
    let mut at = 0;
    let mut last = None;
    let mut bodies = Vec::with_capacity(parts.len());
    for item in parts {
        let (key, body) = item?;
        let bytes = body.as_ref();
        if last.is_some_and(|k| k >= key) {
            return Err(Error::PartsMismatch);
        }
        last = Some(key);
        let len = size(bytes.len())?;
        let end = kernel::unpack(at, at, len, 4 << 20, size(crate::MAX_UPLOAD_BYTES)? - at)
            .ok_or(Error::FamilyTooLarge)?;
        out.extend(key.to_le_bytes());
        out.extend(at.to_le_bytes());
        out.extend(len.to_le_bytes());
        out.extend(content(bytes)?);
        bodies.push(body);
        at = end;
    }
    if !kernel::pack_fits(size(out.len())? + at, size(crate::MAX_UPLOAD_BYTES)?, count) {
        return Err(Error::FamilyTooLarge);
    }
    for body in bodies {
        out.extend_from_slice(body.as_ref());
    }
    Ok(out)
}

fn take<const N: usize>(src: &mut &[u8]) -> Result<[u8; N], Error> {
    let (head, tail) = src.split_first_chunk().ok_or(Error::PartsMismatch)?;
    *src = tail;
    Ok(*head)
}

pub(crate) struct Pack<'a> {
    pub parts: Vec<PartIdentity>,
    pub payloads: Vec<&'a [u8]>,
    pub logical: u64,
}

impl<'a> Pack<'a> {
    pub fn parse(mut wire: &'a [u8], ceiling: u64, limits: FamilyLimits) -> Result<Self, Error> {
        let bytes = size(wire.len())?;
        if take::<4>(&mut wire)? != MAGIC {
            return Err(Error::PartsMismatch);
        }
        let count = u32::from_le_bytes(take(&mut wire)?);
        if !kernel::pack_fits(bytes, ceiling, count) || u64::from(count) > limits.max_parts {
            return Err(Error::FamilyTooLarge);
        }
        let n = usize::try_from(count).map_err(|_| Error::FamilyTooLarge)?;
        let (mut directory, mut payload) = wire
            .split_at_checked(n * ENTRY)
            .ok_or(Error::PartsMismatch)?;
        let mut parts = Vec::with_capacity(n);
        let mut payloads = Vec::with_capacity(n);
        let mut at = 0;
        let mut last = None;
        for _ in 0..n {
            let key = u64::from_le_bytes(take(&mut directory)?);
            let offset = u64::from_le_bytes(take(&mut directory)?);
            let len = u64::from_le_bytes(take(&mut directory)?);
            let digest = take(&mut directory)?;
            if last.is_some_and(|k| k >= key) || offset != at || len == 0 {
                return Err(Error::PartsMismatch);
            }
            last = Some(key);
            at = kernel::unpack(
                at,
                offset,
                len,
                limits.max_part_bytes,
                limits.max_bytes - at,
            )
            .ok_or(Error::FamilyTooLarge)?;
            let len_usize = usize::try_from(len).map_err(|_| Error::FamilyTooLarge)?;
            let (body, tail) = payload
                .split_at_checked(len_usize)
                .ok_or(Error::PartsMismatch)?;
            parts.push(PartIdentity {
                key,
                digest,
                bytes: len,
            });
            payloads.push(body);
            payload = tail;
        }
        if !payload.is_empty() {
            return Err(Error::PartsMismatch);
        }
        Ok(Self {
            parts,
            payloads,
            logical: at,
        })
    }
}
