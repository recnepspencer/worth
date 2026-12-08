//! Compile-time type fingerprints.

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01b3;

const fn mix_byte(state: u64, byte: u8) -> u64 {
    (state ^ byte as u64).wrapping_mul(FNV_PRIME)
}

const fn mix_u64(mut state: u64, value: u64) -> u64 {
    let mut shift = 0;
    while shift < 64 {
        state = mix_byte(state, (value >> shift) as u8);
        shift += 8;
    }
    state
}

const fn mix_str(mut state: u64, text: &str) -> u64 {
    let bytes = text.as_bytes();
    // Length first, so ("ab", "c") and ("a", "bc") never collide by framing.
    state = mix_u64(state, bytes.len() as u64);
    let mut index = 0;
    while index < bytes.len() {
        state = mix_byte(state, bytes[index]);
        index += 1;
    }
    state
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
            schema_digest: mix_str(mix_u64(self.schema_digest, tag as u64), name),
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
            mix_u64(mix_str(FNV_OFFSET, self.namespace), self.version as u64),
            self.schema_digest,
        )
    }
}
