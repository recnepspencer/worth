//! The scope-partitioned BM25 corpus over one text field, or over the text
//! the aspect's extractor yields. Ranking folds only what the audience may
//! see, before scoring and pruning (worth-authz).
//!
//! The corpus keeps its trees on the home's pages: every commit carries it
//! forward incrementally, a checkpoint flushes it with the head, and a
//! reopen opens it on its cold roots without re-indexing a document.

use worth_authz::{FieldPolicy, RowRef, ScopedCorpus, TextDocument};
use worth_id::{EntityId, ScopeKey};
use worth_value::Value;

use super::corpus::{corpus_error, corpus_roots, root_pages, CorpusPages, CorpusRootPages};
use crate::pages::Pages;
use crate::Error;

/// Lower-cased alphanumeric runs.
pub(crate) fn tokens(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// The tokens of every text value of `values`, in order.
pub(super) fn text_tokens(values: &[Value]) -> Vec<String> {
    values
        .iter()
        .filter_map(|value| {
            if let Value::Text(text) = value {
                Some(tokens(text))
            } else {
                None
            }
        })
        .flatten()
        .collect()
}

pub(super) type Corpus = ScopedCorpus<CorpusPages>;

#[derive(Clone)]
pub(super) struct TextIndex {
    pub(super) field: usize,
    pub(super) policy: FieldPolicy,
    pub(super) corpus: Corpus,
}

impl TextIndex {
    pub(super) fn new(field: usize, policy: FieldPolicy, pages: &Pages) -> Result<Self, Error> {
        Ok(Self {
            field,
            policy,
            corpus: ScopedCorpus::in_store(policy, CorpusPages::over(pages))?,
        })
    }

    /// The index a flush left behind `roots`, with no document re-indexed.
    pub(super) fn reopened(
        field: usize,
        policy: FieldPolicy,
        pages: &Pages,
        roots: CorpusRootPages,
    ) -> Result<Self, Error> {
        let corpus =
            ScopedCorpus::from_cold_roots(policy, CorpusPages::over(pages), corpus_roots(roots))
                .map_err(corpus_error)?;
        Ok(Self {
            field,
            policy,
            corpus,
        })
    }

    /// The corpus flushed, and its root pages.
    pub(super) fn flushed(&self) -> Result<(Corpus, CorpusRootPages), Error> {
        let corpus = self.corpus.flush()?;
        let roots = corpus
            .roots()
            .ok_or(Error::Corrupt("a flushed corpus kept a resident root"))?;
        let pages = root_pages(&roots);
        Ok((corpus, pages))
    }

    /// Indexes `tokens` as `entity`'s document in `scope`, or drops its
    /// document when it has none.
    pub(super) fn update(
        &mut self,
        entity: EntityId,
        scope: ScopeKey,
        tokens: Option<Vec<String>>,
    ) -> Result<(), Error> {
        match tokens {
            Some(tokens) => self
                .corpus
                .upsert(TextDocument::new(RowRef::new(entity, scope), tokens))?,
            None => {
                self.corpus.remove(entity)?;
            }
        }
        Ok(())
    }
}
