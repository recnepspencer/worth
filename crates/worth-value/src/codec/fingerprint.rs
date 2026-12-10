//! Compile-time type fingerprints.

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01b3;

const fn mix_byte(state: u64, byte: u8) -> u64 {
    (state ^ u64::from_le_bytes([byte, 0, 0, 0, 0, 0, 0, 0])).wrapping_mul(FNV_PRIME)
}

/// Folds `bytes` in order, one byte at a time.
const fn mix_bytes(mut state: u64, mut rest: &[u8]) -> u64 {
    while let [byte, tail @ ..] = rest {
        state = mix_byte(state, *byte);
        rest = tail;
    }
    state
}

/// Folds the eight little-endian bytes of `value`, lowest first.
const fn mix_u64(state: u64, value: u64) -> u64 {
    mix_bytes(state, &value.to_le_bytes())
}

/// Folds a `u16` widened to its `u64` value.
const fn mix_u16(state: u64, value: u16) -> u64 {
    let [low, high] = value.to_le_bytes();
    mix_u64(state, u64::from_le_bytes([low, high, 0, 0, 0, 0, 0, 0]))
}

/// The byte length of `text` as the `u64` value folded into a fingerprint.
const fn text_length_word(text: &str) -> u64 {
    let mut word = [0u8; 8];
    let length = text.len().to_le_bytes();
    let mut rest: &[u8] = &length;
    let mut slots: &mut [u8] = &mut word;
    while let ([byte, bytes_tail @ ..], [slot, slots_tail @ ..]) = (rest, slots) {
        *slot = *byte;
        rest = bytes_tail;
        slots = slots_tail;
    }
    u64::from_le_bytes(word)
}

const fn mix_str(state: u64, text: &str) -> u64 {
    // Length first, so ("ab", "c") and ("a", "bc") never collide by framing.
    mix_bytes(mix_u64(state, text_length_word(text)), text.as_bytes())
}

/// `(namespace, version, schema_digest)` of a binary value type.
///
/// Column bytes begin with [`TypeFingerprint::wire_tag`], so two types with
/// identical byte layouts never decode each other's bytes. The digest folds
/// in every field name and field fingerprint, so renaming or retyping a field
/// changes it.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct TypeFingerprint {
    namespace: &'static str,
    version: u16,
    schema_digest: u64,
}

impl TypeFingerprint {
    /// A type named `namespace` at schema `version`, before its fields.
    pub const fn new(namespace: &'static str, version: u16) -> Self {
        Self {
            namespace,
            version,
            schema_digest: FNV_OFFSET,
        }
    }

    /// Folds in one field (or one enum variant payload) by name and type.
    pub const fn field(self, name: &'static str, ty: TypeFingerprint) -> Self {
        Self {
            schema_digest: mix_u64(mix_str(self.schema_digest, name), ty.wire_tag()),
            ..self
        }
    }

    /// Folds in one enum variant's tag and name; follow with its fields.
    pub const fn variant(self, tag: u16, name: &'static str) -> Self {
        Self {
            schema_digest: mix_str(mix_u16(self.schema_digest, tag), name),
            ..self
        }
    }

    pub const fn namespace(self) -> &'static str {
        self.namespace
    }

    pub const fn version(self) -> u16 {
        self.version
    }

    pub const fn schema_digest(self) -> u64 {
        self.schema_digest
    }

    /// The 64-bit tag written ahead of column bytes.
    pub const fn wire_tag(self) -> u64 {
        mix_u64(
            mix_u16(mix_str(FNV_OFFSET, self.namespace), self.version),
            self.schema_digest,
        )
    }
}
