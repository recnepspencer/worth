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

/// `value` as the `u64` folded into a fingerprint.
const fn usize_word(value: usize) -> u64 {
    let mut word = [0u8; 8];
    let length = value.to_le_bytes();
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
    mix_bytes(mix_u64(state, usize_word(text.len())), text.as_bytes())
}

/// `(namespace, version, schema_digest)` of a binary value type.
///
/// Column bytes begin with [`TypeFingerprint::wire_tag`], so two types with
/// identical byte layouts never decode each other's bytes. The digest folds
/// in every field name and field fingerprint, so renaming or retyping a field
/// changes it.
///
/// Only `#[derive(WorthBinaryValue)]` and the platform's built-in codecs
/// build fingerprints, through doc-hidden functions; there is no documented
/// constructor to call by hand:
///
/// ```compile_fail,E0599
/// let _ = worth_value::TypeFingerprint::new("acme.point", 1);
/// ```
///
/// A *framed* fingerprint belongs to a type that evolves by appending
/// fields (`#[worth(since = N)]`): nested inside another value it is
/// written in a length-delimited frame that carries its own wire tag, so an
/// enclosing wire tag folds only its [`Self::namespace`] lineage and
/// admits every layout the frame's tag names. The schema digest, and so
/// [`Self::identity_tag`] and equality, still fold every field's complete
/// identity: `Option<Reading<u16>>` and `Option<Reading<u32>>` share a wire
/// lineage but are different types. An *opaque* fingerprint belongs to a
/// byte-payload newtype with a declared byte bound.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct TypeFingerprint {
    namespace: &'static str,
    version: u16,
    schema_digest: u64,
    /// The digest [`Self::wire_tag`] folds: framed fields by lineage.
    wire_digest: u64,
    framed: bool,
    evolves: bool,
    opaque_max_bytes: Option<usize>,
}

impl TypeFingerprint {
    /// A type named `namespace` at schema `version`, before its fields.
    #[doc(hidden)]
    pub const fn __derived_new(namespace: &'static str, version: u16) -> Self {
        Self {
            namespace,
            version,
            schema_digest: FNV_OFFSET,
            wire_digest: FNV_OFFSET,
            framed: false,
            evolves: false,
            opaque_max_bytes: None,
        }
    }

    /// Folds in one field (or one enum variant payload) by name and type.
    #[doc(hidden)]
    pub const fn __derived_field(self, name: &'static str, ty: TypeFingerprint) -> Self {
        Self {
            schema_digest: mix_u64(mix_str(self.schema_digest, name), ty.identity_tag()),
            wire_digest: mix_u64(mix_str(self.wire_digest, name), ty.folded_tag()),
            evolves: self.evolves || ty.evolves,
            ..self
        }
    }

    /// Folds in one enum variant's tag and name; follow with its fields.
    #[doc(hidden)]
    pub const fn __derived_variant(self, tag: u16, name: &'static str) -> Self {
        Self {
            schema_digest: mix_str(mix_u16(self.schema_digest, tag), name),
            wire_digest: mix_str(mix_u16(self.wire_digest, tag), name),
            ..self
        }
    }

    /// Marks an evolving type: nested, its values are framed and carry this
    /// layout's wire tag. `since` is the version each field was added in,
    /// in field order. Only the schema digest folds the marker and the
    /// schedule, so the identity of an evolving type differs from that of
    /// an otherwise identical type that does not evolve, or evolves on
    /// another schedule, while the wire tag stays that of the fields alone.
    #[doc(hidden)]
    pub const fn __derived_framed(self, mut since: &[u16]) -> Self {
        let mut schema_digest = mix_str(self.schema_digest, "worth.framed");
        while let [version, rest @ ..] = since {
            schema_digest = mix_u16(schema_digest, *version);
            since = rest;
        }
        Self {
            schema_digest,
            framed: true,
            evolves: true,
            ..self
        }
    }

    /// Marks an opaque byte payload of at most `max_bytes` bytes and folds
    /// the bound in, so payloads of different bounds never share a tag.
    #[doc(hidden)]
    pub const fn __derived_opaque(self, max_bytes: usize) -> Self {
        let bound = usize_word(max_bytes);
        Self {
            schema_digest: mix_str(mix_u64(self.schema_digest, bound), "opaque"),
            wire_digest: mix_str(mix_u64(self.wire_digest, bound), "opaque"),
            opaque_max_bytes: Some(max_bytes),
            ..self
        }
    }

    pub const fn namespace(self) -> &'static str {
        self.namespace
    }

    pub const fn version(self) -> u16 {
        self.version
    }

    /// The digest of every field name and every field's complete type.
    pub const fn schema_digest(self) -> u64 {
        self.schema_digest
    }

    /// Whether values are framed when nested; see the type's docs.
    pub const fn is_framed(self) -> bool {
        self.framed
    }

    /// Whether this type, or any type it holds, admits earlier layouts.
    /// Its values then have no single stored image: a value written in an
    /// earlier layout reads back upgraded but stays stored as written, so
    /// stored bytes never stand in for its values in a comparison.
    pub const fn evolves(self) -> bool {
        self.evolves
    }

    /// The byte bound of an opaque payload type; `None` for any other.
    pub const fn opaque_max_bytes(self) -> Option<usize> {
        self.opaque_max_bytes
    }

    /// The 64-bit tag written ahead of column bytes.
    pub const fn wire_tag(self) -> u64 {
        tag(self.namespace, self.version, self.wire_digest)
    }

    /// The 64-bit tag of the complete type: equal to [`Self::wire_tag`]
    /// unless the type evolves, and different for any two different types
    /// even where their wire tags coincide.
    pub const fn identity_tag(self) -> u64 {
        tag(self.namespace, self.version, self.schema_digest)
    }

    /// What an enclosing fingerprint folds for a field of this type: the
    /// wire tag, or for a framed type its lineage alone, since each frame
    /// carries the wire tag of the layout inside it.
    const fn folded_tag(self) -> u64 {
        if self.framed {
            mix_str(mix_str(FNV_OFFSET, "worth.framed"), self.namespace)
        } else {
            self.wire_tag()
        }
    }
}

const fn tag(namespace: &str, version: u16, digest: u64) -> u64 {
    mix_u64(mix_u16(mix_str(FNV_OFFSET, namespace), version), digest)
}
