//! Little-endian field layout shared by every durable record: a writer that
//! appends fixed-width fields and a reader that refuses to run past its
//! input.

use worth_id::{u32_to_usize, usize_to_u64};

use crate::Error;

/// Appends fixed-width little-endian fields.
#[derive(Default)]
pub(crate) struct LeWriter {
    bytes: Vec<u8>,
}

impl LeWriter {
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        Self {
            bytes: Vec::with_capacity(capacity),
        }
    }

    pub(crate) fn u8(&mut self, value: u8) -> &mut Self {
        self.bytes.push(value);
        self
    }

    pub(crate) fn u32(&mut self, value: u32) -> &mut Self {
        self.bytes.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub(crate) fn u64(&mut self, value: u64) -> &mut Self {
        self.bytes.extend_from_slice(&value.to_le_bytes());
        self
    }

    /// A `u32` element count; a count the field cannot carry makes the
    /// record [`Error::TooLarge`] for its format.
    pub(crate) fn count(&mut self, count: usize) -> Result<&mut Self, Error> {
        let field = u32::try_from(count).map_err(|_| Error::TooLarge {
            bytes: usize_to_u64(count),
            limit: u64::from(u32::MAX),
        })?;
        Ok(self.u32(field))
    }

    pub(crate) fn bytes(&mut self, value: &[u8]) -> &mut Self {
        self.bytes.extend_from_slice(value);
        self
    }

    pub(crate) fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The fields so far.
    pub(crate) fn finish(self) -> Vec<u8> {
        self.bytes
    }

    /// The fields so far, followed by their CRC32C.
    pub(crate) fn finish_with_crc(mut self) -> Vec<u8> {
        let crc = crate::crc32c::checksum(&[&self.bytes]);
        self.bytes.extend_from_slice(&crc.to_le_bytes());
        self.bytes
    }
}

/// Only another decimal version of this exact family is incompatible.
/// A flipped version bit can itself spell a version (PIX3 -> PIX2). If
/// restoring the current magic reproduces the stored CRC, leave the damaged
/// bytes to the normal corruption path. Never decode or repair them here.
pub(crate) fn check_version(
    name: &str,
    bytes: &[u8],
    expected: &[u8; 8],
    [first, second]: [&[u8]; 2],
) -> Result<(), Error> {
    let Some((body, crc)) = bytes.split_last_chunk::<4>() else {
        return Ok(());
    };
    let Some((found, rest)) = body.split_first_chunk::<8>() else {
        return Ok(());
    };
    let [family @ .., version] = found;
    let [wanted @ .., current] = expected;
    if family == wanted
        && version.is_ascii_digit()
        && version != current
        && crate::crc32c::checksum(&[first, second, expected, rest]) != u32::from_le_bytes(*crc)
    {
        return Err(Error::UnsupportedFormat {
            name: name.to_owned(),
            expected: *expected,
            found: *found,
        });
    }
    Ok(())
}

/// Reads fixed-width little-endian fields from a named artifact; every read
/// past the end is a [`Error::Corrupt`] naming the artifact and offset.
pub(crate) struct LeReader<'a> {
    name: &'a str,
    bytes: &'a [u8],
    at: usize,
}

impl<'a> LeReader<'a> {
    pub(crate) fn new(name: &'a str, bytes: &'a [u8]) -> Self {
        Self { name, bytes, at: 0 }
    }

    pub(crate) fn versioned(
        name: &'a str,
        bytes: &'a [u8],
        magic: &[u8; 8],
    ) -> Result<Self, Error> {
        check_version(name, bytes, magic, [&[], &[]])?;
        let mut reader = Self::checked(name, bytes)?;
        reader.expect(magic, "invalid storage magic")?;
        Ok(reader)
    }

    /// A reader over `bytes` without its trailing CRC32C, once that CRC matches.
    pub(crate) fn checked(name: &'a str, bytes: &'a [u8]) -> Result<Self, Error> {
        let Some((body, crc)) = bytes.split_last_chunk::<4>() else {
            return Err(Error::corrupt(name, 0, "shorter than its checksum"));
        };
        if crate::crc32c::checksum(&[body]) != u32::from_le_bytes(*crc) {
            return Err(Error::corrupt(
                name,
                usize_to_u64(body.len()),
                "checksum mismatch",
            ));
        }
        Ok(Self::new(name, body))
    }

    pub(crate) fn take(&mut self, len: usize) -> Result<&'a [u8], Error> {
        let rest = self.rest();
        let Some((field, _)) = rest.split_at_checked(len) else {
            return Err(self.truncated());
        };
        self.at += len;
        Ok(field)
    }

    pub(crate) fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let Some(field) = self.rest().first_chunk::<N>() else {
            return Err(self.truncated());
        };
        self.at += N;
        Ok(*field)
    }

    pub(crate) fn u8(&mut self) -> Result<u8, Error> {
        let [value] = self.array::<1>()?;
        Ok(value)
    }

    pub(crate) fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    pub(crate) fn u64(&mut self) -> Result<u64, Error> {
        Ok(u64::from_le_bytes(self.array()?))
    }

    /// A `u32` element count, refused when `count * element_bytes` cannot fit
    /// in the remaining input (so a forged count never preallocates).
    pub(crate) fn count(&mut self, element_bytes: usize) -> Result<usize, Error> {
        let at = self.offset();
        let count = u32_to_usize(self.u32()?);
        let remaining = self.rest().len();
        if count
            .checked_mul(element_bytes)
            .is_none_or(|need| need > remaining)
        {
            return Err(Error::corrupt(
                self.name,
                at,
                "element count exceeds the record",
            ));
        }
        Ok(count)
    }

    pub(crate) fn expect(&mut self, magic: &[u8], reason: &'static str) -> Result<(), Error> {
        let at = self.offset();
        if self.take(magic.len())? != magic {
            return Err(Error::corrupt(self.name, at, reason));
        }
        Ok(())
    }

    /// Refuses trailing bytes after the last field.
    pub(crate) fn end(&self) -> Result<(), Error> {
        if !self.rest().is_empty() {
            return Err(Error::corrupt(self.name, self.offset(), "trailing bytes"));
        }
        Ok(())
    }

    /// The unread input; empty once every field is read.
    pub(crate) fn rest(&self) -> &'a [u8] {
        self.bytes.get(self.at..).unwrap_or_default()
    }

    fn offset(&self) -> u64 {
        usize_to_u64(self.at)
    }

    fn truncated(&self) -> Error {
        Error::corrupt(self.name, self.offset(), "truncated field")
    }
}
