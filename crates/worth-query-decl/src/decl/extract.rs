//! Computed index keys: pure extractors that turn one field's content (its
//! text, inline bytes or blob bytes) into the keys a postings index posts a
//! row under, or the terms a BM25 index ranks.

use std::fmt;

use worth_authz::FieldPolicy;
use worth_id::{Derivation, Domain};
use worth_value::{MergeLaw, OrderedKey, Value};

use crate::field::FieldType;
use crate::{field::FieldShape, Error};

/// The pure extraction function of a [`WorthExtractor`].
pub type ExtractFn = fn(&[u8]) -> Result<Vec<Value>, Error>;

fn lower_extract<X: WorthExtractor>(content: &[u8]) -> Result<Vec<Value>, Error> {
    X::extract(content)?
        .into_iter()
        .map(FieldType::to_value)
        .collect()
}

/// One extractor: its persisted identity and its function. Two extractors
/// are the same when their name, version and key type agree. Changing what an
/// extractor yields means a new version, so stored postings rebuild.
#[derive(Clone, Copy)]
pub struct ExtractorDecl {
    name: &'static str,
    version: u16,
    key: FieldShape,
    extract: ExtractFn,
}

impl ExtractorDecl {
    pub const fn of<X: WorthExtractor>() -> Self {
        assert!(
            !X::Key::SHAPE.is_optional() && X::Key::SHAPE.kind().is_ordered(),
            "extractor keys must be required ordered field types"
        );
        Self {
            name: X::NAME,
            version: X::VERSION,
            key: X::Key::SHAPE,
            extract: lower_extract::<X>,
        }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    pub const fn key(&self) -> FieldShape {
        self.key
    }

    pub const fn version(&self) -> u16 {
        self.version
    }

    /// Stable declaration identity for checkpoint and log admission.
    pub fn binding(self) -> [u8; 32] {
        let hash = Derivation::new(Domain::Declarations)
            .framed(b"extractor")
            .framed(self.name.as_bytes())
            .fixed(&self.version.to_le_bytes());
        key_binding(hash, self.key)
    }

    /// The keys or terms of one field's content: the UTF-8 bytes of text,
    /// inline bytes as stored, or the bytes a blob field refers to.
    pub fn extract(&self, content: &[u8]) -> Result<Vec<Value>, Error> {
        let keys = (self.extract)(content)?;
        if !keys.iter().all(|value| self.key.accepts_key(value)) {
            return Err(Error::invalid(
                self.name,
                "extractor produced a key of the wrong type",
            ));
        }
        Ok(keys)
    }
}

impl crate::field::ElementKeys {
    /// Collection decoding and the ordered type of each extracted key.
    pub fn binding(self) -> [u8; 32] {
        let hash = Derivation::new(Domain::Declarations)
            .framed(b"each")
            .u64(self.identity().identity_tag());
        key_binding(hash, self.shape())
    }
}

// Keep every axis of FieldShape equality in the binding. Optional strings
// use a presence tag to distinguish an absent value from an empty one.
fn key_binding(hash: Derivation, key: FieldShape) -> [u8; 32] {
    let merge = match key.merge() {
        MergeLaw::ThreeWay => 0,
        MergeLaw::DeltaSum => 1,
        MergeLaw::Manual => 2,
        MergeLaw::LastWriterWins => 3,
        MergeLaw::AdditiveSet => 4,
        MergeLaw::PreferRicher => 5,
    };
    let mut hash = hash.fixed(&[
        key.kind().wire_tag(),
        merge,
        u8::from(key.is_optional()),
        u8::from(key.is_key()),
        u8::from(key.is_text()),
        u8::from(key.is_multikey()),
        key.spatial_dimensions().unwrap_or(0),
    ]);
    hash = match key.policy() {
        FieldPolicy::Open => hash.fixed(&[0]),
        FieldPolicy::Sensitive => hash.fixed(&[1]),
        FieldPolicy::Secret => hash.fixed(&[2]),
        FieldPolicy::Capability(id) => hash.fixed(&[3]).fixed(&id.get().to_le_bytes()),
    };
    for text in [key.target(), key.manual_condition()] {
        hash = match text {
            Some(text) => hash.fixed(&[1]).framed(text.as_bytes()),
            None => hash.fixed(&[0]),
        };
    }
    if let Some(id) = key.resolution_ability() {
        hash = hash.fixed(&id.get().to_le_bytes());
    }
    hash.finish()
}

impl PartialEq for ExtractorDecl {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.version == other.version && self.key == other.key
    }
}

impl Eq for ExtractorDecl {}

impl fmt::Debug for ExtractorDecl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExtractorDecl")
            .field("name", &self.name)
            .field("version", &self.version)
            .finish()
    }
}

/// A pure, deterministic key or term extractor, such as trigrams for
/// `grep` or a language tokenizer for BM25. It must answer the same for the
/// same bytes on every machine, so an index fed incrementally equals one
/// built afresh; it never reads a clock, randomness or other rows.
// v2-guard: law-trait
pub trait WorthExtractor: 'static {
    /// The typed ordered key this extractor produces.
    type Key: FieldType + OrderedKey;
    /// The persisted extractor name, such as `acme.trigrams`.
    const NAME: &'static str;
    const VERSION: u16 = 1;

    /// The keys (for a postings index) or terms (for a BM25 index) of `content`.
    fn extract(content: &[u8]) -> Result<Vec<Self::Key>, Error>;
}

/// How a BM25 index orders what it returns. Rank order is part of the
/// declaration, so row disclosure filters hits without re-sorting them.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum RankOrder {
    /// Descending score; equal scores by ascending entity identity.
    Relevance,
    /// Descending score; equal scores by the field at this position,
    /// ascending, then by entity identity.
    RelevanceThen { field: u16 },
}
