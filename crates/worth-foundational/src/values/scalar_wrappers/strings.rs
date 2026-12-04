use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Symbol(pub u32);

#[derive(Clone, Deserialize)]
#[serde(from = "StoredStringWire")]
pub enum InternedString {
    Raw(String),
    Symbol(Symbol),
    Stored(crate::value_shape::StoredValueText),
}

// The process-local seal is transparent to the established textual value.
// Existing diagnostic projections must retain Raw's spelling after a decode.
impl std::fmt::Debug for InternedString {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Raw(text) => formatter.debug_tuple("Raw").field(text).finish(),
            Self::Stored(text) => formatter.debug_tuple("Raw").field(&text.as_str()).finish(),
            Self::Symbol(symbol) => formatter.debug_tuple("Symbol").field(symbol).finish(),
        }
    }
}

// A cache is never a wire variant: preserve both the original name and
// numeric discriminator for serializers that encode variant indices.
impl Serialize for InternedString {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Raw(text) => {
                serializer.serialize_newtype_variant("InternedString", 0, "Raw", text)
            }
            Self::Stored(text) => {
                serializer.serialize_newtype_variant("InternedString", 0, "Raw", text.as_str())
            }
            Self::Symbol(symbol) => {
                serializer.serialize_newtype_variant("InternedString", 1, "Symbol", symbol)
            }
        }
    }
}

// A restored text artifact starts without any codec proof. Serialization keeps
// the existing Raw/Symbol wire vocabulary; seals are never durable authority.
#[derive(Deserialize)]
#[serde(rename = "InternedString")]
enum StoredStringWire {
    Raw(String),
    Symbol(Symbol),
}
impl From<StoredStringWire> for InternedString {
    fn from(value: StoredStringWire) -> Self {
        match value {
            StoredStringWire::Raw(text) => {
                Self::Stored(crate::value_shape::StoredValueText::new(text))
            }
            StoredStringWire::Symbol(symbol) => Self::Symbol(symbol),
        }
    }
}

impl PartialEq for InternedString {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}
impl Eq for InternedString {}
impl PartialOrd for InternedString {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for InternedString {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match (self, other) {
            (Self::Symbol(a), Self::Symbol(b)) => a.cmp(b),
            (Self::Symbol(_), _) => std::cmp::Ordering::Greater,
            (_, Self::Symbol(_)) => std::cmp::Ordering::Less,
            _ => self.raw_text().cmp(&other.raw_text()),
        }
    }
}
impl std::hash::Hash for InternedString {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        // Preserve the original derived Raw/Symbol hash vocabulary. Cached
        // stored text occupies Raw's semantic arm and introduces no new key.
        match self {
            Self::Raw(text) => {
                0_isize.hash(state);
                text.hash(state);
            }
            Self::Stored(text) => {
                0_isize.hash(state);
                text.as_str().hash(state);
            }
            Self::Symbol(symbol) => {
                1_isize.hash(state);
                symbol.hash(state);
            }
        }
    }
}

impl InternedString {
    pub fn raw(value: impl Into<String>) -> Self {
        Self::Raw(value.into())
    }

    pub fn raw_equals(&self, expected: &str) -> bool {
        self.raw_text() == Some(expected)
    }

    pub fn resolve_text<'a>(
        &'a self,
        resolve_symbol: impl FnOnce(Symbol) -> Option<&'a str>,
    ) -> Option<&'a str> {
        self.raw_text()
            .or_else(|| self.as_symbol().and_then(resolve_symbol))
    }

    pub fn canonical_text(&self) -> std::borrow::Cow<'_, str> {
        match self {
            Self::Raw(raw) => std::borrow::Cow::Borrowed(raw.as_str()),
            Self::Stored(raw) => std::borrow::Cow::Borrowed(raw.as_str()),
            Self::Symbol(symbol) => std::borrow::Cow::Owned(format!("symbol:{}", symbol.0)),
        }
    }

    pub fn into_raw_text(self) -> Option<String> {
        match self {
            Self::Raw(text) => Some(text),
            Self::Stored(text) => Some(text.as_str().to_owned()),
            Self::Symbol(_) => None,
        }
    }

    pub fn raw_text(&self) -> Option<&str> {
        match self {
            Self::Raw(text) => Some(text),
            Self::Stored(text) => Some(text.as_str()),
            Self::Symbol(_) => None,
        }
    }

    pub fn owned_retained_bytes(&self) -> usize {
        match self {
            Self::Raw(value) => crate::allocation_layout::live_vec_bytes::<u8>(value.capacity()),
            Self::Stored(value) => value.owned_retained_bytes(),
            Self::Symbol(_) => 0,
        }
    }

    pub(crate) fn visit_allocations(
        &self,
        ancestor_unique: bool,
        owner_birth_seq: Option<u64>,
        visitor: &mut dyn crate::aspects::FoundationalAllocationVisitor,
    ) {
        match self {
            Self::Raw(value) => crate::aspects::allocation_visitor::visit_string_buffer(
                value,
                ancestor_unique,
                owner_birth_seq,
                visitor,
            ),
            Self::Stored(value) => {
                value.visit_allocations(ancestor_unique, owner_birth_seq, visitor)
            }
            Self::Symbol(_) => {}
        }
    }

    pub(crate) fn visit_new_allocations(
        &self,
        previous: Option<&Self>,
        ancestor_unique: bool,
        owner_birth_seq: Option<u64>,
        visitor: &mut dyn crate::aspects::FoundationalAllocationVisitor,
    ) {
        match (self, previous) {
            (Self::Stored(current), Some(Self::Stored(prior))) => {
                current.visit_new_allocations(
                    Some(prior),
                    ancestor_unique,
                    owner_birth_seq,
                    visitor,
                );
            }
            _ => self.visit_allocations(ancestor_unique, owner_birth_seq, visitor),
        }
    }

    pub fn as_symbol(&self) -> Option<Symbol> {
        match self {
            Self::Raw(_) | Self::Stored(_) => None,
            Self::Symbol(symbol) => Some(*symbol),
        }
    }
}

impl From<&str> for InternedString {
    fn from(value: &str) -> Self {
        Self::Raw(value.to_string())
    }
}

impl From<String> for InternedString {
    fn from(value: String) -> Self {
        Self::Raw(value)
    }
}

pub type CanonicalString = InternedString;

pub fn encode_canonical_text_hex(value: &str) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::with_capacity(value.len() * 2);
    for byte in value.bytes() {
        encoded.push(DIGITS[usize::from(byte >> 4)] as char);
        encoded.push(DIGITS[usize::from(byte & 0x0f)] as char);
    }
    encoded
}

pub fn decode_canonical_text_hex(value: &str) -> Option<String> {
    let (pairs, remainder) = value.as_bytes().as_chunks::<2>();
    if !remainder.is_empty() {
        return None;
    }
    let bytes = pairs
        .iter()
        .map(|pair| {
            hex_nibble(pair[0])?
                .checked_mul(16)?
                .checked_add(hex_nibble(pair[1])?)
        })
        .collect::<Option<Vec<_>>>()?;
    String::from_utf8(bytes).ok()
}

fn hex_nibble(value: u8) -> Option<u8> {
    match value {
        b'0'..=b'9' => Some(value - b'0'),
        b'a'..=b'f' => Some(value - b'a' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{decode_canonical_text_hex, encode_canonical_text_hex};

    #[test]
    fn canonical_text_hex_round_trips_unicode_and_rejects_foreign_spellings() {
        let value = "β;line\nbreak";
        let encoded = encode_canonical_text_hex(value);
        assert_eq!(decode_canonical_text_hex(&encoded).as_deref(), Some(value));
        assert!(decode_canonical_text_hex("A0").is_none());
        assert!(decode_canonical_text_hex("aβb").is_none());
        assert!(decode_canonical_text_hex("f").is_none());
        assert!(decode_canonical_text_hex("ff").is_none());
    }
    #[test]
    fn stored_text_preserves_the_original_string_key_hash_and_equality() {
        use super::{InternedString, Symbol};
        use std::hash::{DefaultHasher, Hash, Hasher};
        #[derive(Debug, Hash)]
        enum LegacyString {
            Raw(String),
            Symbol(Symbol),
        }
        fn hash(value: &impl Hash) -> u64 {
            let mut hasher = DefaultHasher::new();
            value.hash(&mut hasher);
            hasher.finish()
        }
        for text in ["", "alpha", "β"] {
            let raw = InternedString::Raw(text.to_owned());
            let stored =
                InternedString::Stored(crate::value_shape::StoredValueText::new(text.to_owned()));
            assert_eq!(raw, stored);
            assert_eq!(
                format!("{raw:?}"),
                format!("{:?}", LegacyString::Raw(text.to_owned()))
            );
            assert_eq!(format!("{stored:?}"), format!("{raw:?}"));
            assert_eq!(hash(&raw), hash(&LegacyString::Raw(text.to_owned())));
            assert_eq!(hash(&stored), hash(&raw));
        }
        let symbol = Symbol(7);
        assert_eq!(
            hash(&InternedString::Symbol(symbol)),
            hash(&LegacyString::Symbol(symbol))
        );
    }
}

#[cfg(test)]
mod wire_compatibility;
