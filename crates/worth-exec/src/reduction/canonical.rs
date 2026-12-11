//! Canonical bytes: the one encoding two values share exactly when they are
//! the same value bit for bit, and the treap priority derived from a key's.

/// A value with one canonical byte encoding. Two values encode alike
/// exactly when they are the same value bit for bit, so `-0.0` and `0.0`
/// differ, and a NaN keeps its payload. Variable-length values prefix their
/// length, so a concatenation of encodings decodes one way.
// v2-guard: law-trait
pub trait CanonicalBytes {
    fn write_canonical(&self, out: &mut Vec<u8>);
}

/// A stable partition key: the position of a partition in a reduction,
/// whatever order partitions arrive in.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct PartitionId(u64);

impl PartitionId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

impl CanonicalBytes for PartitionId {
    fn write_canonical(&self, out: &mut Vec<u8>) {
        self.0.write_canonical(out);
    }
}

impl CanonicalBytes for bool {
    fn write_canonical(&self, out: &mut Vec<u8>) {
        out.push(u8::from(*self));
    }
}

impl CanonicalBytes for u32 {
    fn write_canonical(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.to_le_bytes());
    }
}

impl CanonicalBytes for u64 {
    fn write_canonical(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.to_le_bytes());
    }
}

impl CanonicalBytes for i64 {
    fn write_canonical(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.to_le_bytes());
    }
}

/// The IEEE-754 bits: `-0.0` is not `0.0` and every NaN payload is its own.
impl CanonicalBytes for f64 {
    fn write_canonical(&self, out: &mut Vec<u8>) {
        self.to_bits().write_canonical(out);
    }
}

impl CanonicalBytes for String {
    fn write_canonical(&self, out: &mut Vec<u8>) {
        length_prefix(self.len()).write_canonical(out);
        out.extend_from_slice(self.as_bytes());
    }
}

impl<T: CanonicalBytes> CanonicalBytes for Vec<T> {
    fn write_canonical(&self, out: &mut Vec<u8>) {
        length_prefix(self.len()).write_canonical(out);
        for item in self {
            item.write_canonical(out);
        }
    }
}

impl<T: CanonicalBytes> CanonicalBytes for Option<T> {
    fn write_canonical(&self, out: &mut Vec<u8>) {
        match self {
            Some(value) => {
                out.push(1);
                value.write_canonical(out);
            }
            None => out.push(0),
        }
    }
}

impl<A: CanonicalBytes, B: CanonicalBytes> CanonicalBytes for (A, B) {
    fn write_canonical(&self, out: &mut Vec<u8>) {
        self.0.write_canonical(out);
        self.1.write_canonical(out);
    }
}

/// The canonical encoding of `value`.
pub(crate) fn canonical(value: &impl CanonicalBytes) -> Vec<u8> {
    let mut out = Vec::new();
    value.write_canonical(&mut out);
    out
}

/// A key's treap priority: a fixed hash of its canonical bytes (64-bit
/// FNV-1a, then the SplitMix64 finalizer to spread nearby keys), so it
/// depends on the key alone, on every platform and in every run.
pub(super) fn priority_of(key: &impl CanonicalBytes) -> u64 {
    let hash = canonical(key)
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, &byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
        });
    let mixed = (hash ^ (hash >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    mixed ^ (mixed >> 31)
}

/// Supported targets have a `usize` of at most 64 bits.
const _: () = assert!(usize::BITS <= u64::BITS);

/// A length as its canonical `u64` prefix. The assertion above makes the
/// conversion lossless, so the fallback is never taken.
fn length_prefix(len: usize) -> u64 {
    u64::try_from(len).unwrap_or(u64::MAX)
}
