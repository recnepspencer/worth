//! Scope-partitioned BM25 whose corpus statistics are those of the visible
//! documents only, kept in persistent trees over any node store.

mod corpus;
mod document;
mod ln;
mod score;
mod store;

pub use corpus::{CorpusEdit, ScopedCorpus};
pub use document::{CorpusEntry, CorpusStats, TextDocument};
pub use score::RankedRow;
pub use store::{CorpusRoots, CorpusStore, DocumentKey, PostingKey};
