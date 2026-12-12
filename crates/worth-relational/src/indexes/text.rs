//! The scope-partitioned BM25 corpus over one text field, or over the text
//! the aspect's extractor yields. Ranking folds only what the audience may
//! see, before scoring and pruning (worth-authz).
//!
//! The corpus keeps its trees on the home's pages: every commit carries it
//! forward incrementally, a checkpoint flushes it with the head, and a
//! reopen opens it on its cold roots without re-indexing a document.

use worth_authz::{CorpusEdit, FieldPolicy, RowRef, ScopedCorpus, TextDocument};
use worth_value::Value;

use super::corpus::{corpus_error, corpus_roots, root_pages, CorpusPages, CorpusRootPages};
use super::IndexedChange;
use crate::pages::Pages;
use crate::Error;

/// Lower-cased alphanumeric runs.
pub(super) fn tokens(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// The tokens of every text value of `values`, in order.
fn text_tokens(values: &[Value]) -> Vec<String> {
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
        super::corpus::inspect_roots(pages, roots)?;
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

    pub(super) fn update<'a, 'b: 'a>(
        &mut self,
        changes: impl Iterator<Item = &'a IndexedChange<'b>>,
        keys: impl Fn(Option<&[Value]>) -> Result<Option<Vec<Value>>, Error>,
    ) -> Result<(), Error> {
        let mut edits = Vec::new();
        for change in changes {
            let entity = change.key.entity();
            let scope = change
                .text_scope
                .ok_or(Error::Schema("missing text index scope"))?;
            edits.push(match keys(change.after)? {
                Some(text) => CorpusEdit::Upsert(TextDocument::new(
                    RowRef::new(entity, scope),
                    text_tokens(&text),
                )),
                None => CorpusEdit::Remove(entity),
            });
        }
        self.corpus.edit_batch(edits)
    }
}
