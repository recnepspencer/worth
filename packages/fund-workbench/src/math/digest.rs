//! 64-bit FNV-1a over little-endian words.

/// Detects accidental change: every one-byte change alters it. It is not
/// cryptographic, so it never stands in for checking the contents.
#[derive(Clone, Copy, Debug)]
pub(super) struct Fnv1a(u64);

impl Fnv1a {
    /// A digest whose `domain` keeps it apart from other uses.
    pub(super) fn new(domain: &[u8]) -> Self {
        Self(0xcbf2_9ce4_8422_2325).bytes(domain)
    }

    pub(super) fn bytes(self, bytes: &[u8]) -> Self {
        Self(bytes.iter().fold(self.0, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
        }))
    }

    pub(super) fn finish(self) -> u64 {
        self.0
    }
}
