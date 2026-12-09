//! Scope-partitioned BM25 whose corpus statistics are those of the visible
//! documents only.

mod corpus;
mod ln;
mod score;

pub use corpus::{ScopedCorpus, TextDocument};
pub use score::RankedRow;
