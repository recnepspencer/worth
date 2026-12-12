//! Bounded byte strings and fixed-width binary identities.

use std::sync::Arc;

use crate::Error;

/// An immutable, shared byte payload whose length fits a `u32`-framed value.
/// Cloning shares the bytes; it never copies them.
///
/// Equality and ordering are bytewise; they carry no domain meaning.
#[derive(Clone, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct InlineBytes(Arc<[u8]>);

impl InlineBytes {
    /// One tag byte and four length bytes share the `u32` frame.
    pub const MAXIMUM_LENGTH: usize = 0xFFFF_FFFF - 5;

    /// Freezes the caller's bytes after checking their length.
    pub fn try_new(bytes: impl Into<Arc<[u8]>>) -> Result<Self, Error> {
        let bytes = bytes.into();
        Self::admit_length(bytes.len())?;
        Ok(Self(bytes))
    }

    /// Copies a fixed-size array, checking its length when the program is
    /// compiled. An array longer than [`Self::MAXIMUM_LENGTH`] does not build:
    ///
    /// ```compile_fail
    /// use worth_value::InlineBytes;
    /// let oversized: fn(&[u8; InlineBytes::MAXIMUM_LENGTH + 1]) -> InlineBytes =
    ///     InlineBytes::from_array;
    /// ```
    ///
    /// ```
    /// use worth_value::InlineBytes;
    /// let largest: fn(&[u8; InlineBytes::MAXIMUM_LENGTH]) -> InlineBytes =
    ///     InlineBytes::from_array;
    /// assert_eq!(InlineBytes::from_array(&[1, 2, 3]).as_bytes(), &[1, 2, 3]);
    /// ```
    pub fn from_array<const N: usize>(bytes: &[u8; N]) -> Self {
        const {
            assert!(
                N <= Self::MAXIMUM_LENGTH,
                "InlineBytes holds at most MAXIMUM_LENGTH bytes"
            )
        };
        Self(Arc::from(bytes.as_slice()))
    }

    /// Checks a wire length before a decoder allocates.
    pub const fn admit_length(length: usize) -> Result<(), Error> {
        if length > Self::MAXIMUM_LENGTH {
            Err(Error::TooLarge {
                length,
                maximum: Self::MAXIMUM_LENGTH,
            })
        } else {
            Ok(())
        }
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub(crate) fn detached(&self) -> Self {
        Self(Arc::from(self.as_bytes()))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// An owned, mutable copy of the bytes.
    pub fn to_vec(&self) -> Vec<u8> {
        self.0.to_vec()
    }
}

/// A 32-byte persistent name: the identity a naming lineage assigns to a
/// topological or semantic subject. Opaque; never text.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct PersistentNameId([u8; 32]);

impl PersistentNameId {
    pub const WIRE_BYTES: usize = 32;

    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub const fn to_bytes(self) -> [u8; 32] {
        self.0
    }
}

/// A committed, immutable reference to blob content: 73 canonical bytes.
///
/// Layout: format byte `1`, SHA-256 content digest (32), chunk-tree root
/// digest (32), content length (8, little-endian).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct BlobRef {
    content: [u8; 32],
    chunk_root: [u8; 32],
    length: u64,
}

impl BlobRef {
    pub const WIRE_BYTES: usize = 73;
    const FORMAT: u8 = 1;

    pub const fn new(content: [u8; 32], chunk_root: [u8; 32], length: u64) -> Self {
        Self {
            content,
            chunk_root,
            length,
        }
    }

    pub const fn content_digest(&self) -> [u8; 32] {
        self.content
    }

    pub const fn chunk_root(&self) -> [u8; 32] {
        self.chunk_root
    }

    pub const fn length(&self) -> u64 {
        self.length
    }

    pub fn to_bytes(&self) -> [u8; Self::WIRE_BYTES] {
        let mut bytes = [0; Self::WIRE_BYTES];
        bytes[0] = Self::FORMAT;
        bytes[1..33].copy_from_slice(&self.content);
        bytes[33..65].copy_from_slice(&self.chunk_root);
        bytes[65..].copy_from_slice(&self.length.to_le_bytes());
        bytes
    }

    /// Every 73-byte string with format byte `1` is a reference; others refuse.
    pub fn from_bytes(bytes: &[u8; Self::WIRE_BYTES]) -> Result<Self, Error> {
        if bytes[0] != Self::FORMAT {
            return Err(Error::UnknownTag {
                tag: u16::from(bytes[0]),
            });
        }
        let mut content = [0; 32];
        let mut chunk_root = [0; 32];
        let mut length = [0; 8];
        content.copy_from_slice(&bytes[1..33]);
        chunk_root.copy_from_slice(&bytes[33..65]);
        length.copy_from_slice(&bytes[65..]);
        Ok(Self::new(content, chunk_root, u64::from_le_bytes(length)))
    }
}
