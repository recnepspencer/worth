//! Computed index keys: pure extractors that turn one field's content (its
//! text, inline bytes or blob bytes) into the keys a postings index posts a
//! row under, or the terms a BM25 index ranks.

use std::fmt;

use worth_value::Value;

use crate::Error;

/// The pure extraction function of a [`WorthExtractor`].
pub type ExtractFn = fn(&[u8]) -> Result<Vec<Value>, Error>;

/// One extractor: its persisted identity and its function. Two extractors
/// are the same when their name and version are; changing what an
/// extractor yields means a new version, so stored postings rebuild.
#[derive(Clone, Copy)]
pub struct ExtractorDecl {
    name: &'static str,
    version: u16,
    extract: ExtractFn,
}

impl ExtractorDecl {
    pub const fn of<X: WorthExtractor>() -> Self {
        Self {
            name: X::NAME,
            version: X::VERSION,
            extract: X::extract,
        }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    pub const fn version(&self) -> u16 {
        self.version
    }

    /// The keys or terms of one field's content: the UTF-8 bytes of text,
    /// inline bytes as stored, or the bytes a blob field refers to.
    pub fn extract(&self, content: &[u8]) -> Result<Vec<Value>, Error> {
        (self.extract)(content)
    }
}

impl PartialEq for ExtractorDecl {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.version == other.version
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
    /// The persisted extractor name, such as `acme.trigrams`.
    const NAME: &'static str;
    const VERSION: u16 = 1;

    /// The keys (for a postings index) or terms (for a BM25 index, each a
    /// text value) of `content`.
    fn extract(content: &[u8]) -> Result<Vec<Value>, Error>;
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
