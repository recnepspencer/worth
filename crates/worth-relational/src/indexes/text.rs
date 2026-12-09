//! The scope-partitioned BM25 corpus over one text field. Ranking folds only
//! what the audience may see, before scoring and pruning (worth-authz).
//!
//! The indexed documents live in a paged tree. `worth-authz`'s corpus keeps
//! heap trees only, so it is built from the documents the first time a
//! snapshot ranks, and carried forward incrementally by every later commit.

use std::sync::{Arc, OnceLock};

use worth_authz::{FieldPolicy, RowRef, ScopedCorpus, TextDocument};
use worth_id::{EntityId, ScopeKey};
use worth_ptree::{Count, PTree};
use worth_value::Value;

use crate::pages::{Incoming, Outgoing, PageCodec, PagedTreeStore, Pages};
use crate::Error;

/// Lower-cased alphanumeric runs.
pub(crate) fn tokens(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// One entity's indexed text: its disclosure scope and tokens.
#[derive(Clone)]
pub(super) struct TextEntry {
    scope: ScopeKey,
    tokens: Arc<[String]>,
}

impl PageCodec for TextEntry {
    type Wire = (u64, Vec<String>);

    fn wire(&self, _: &mut Outgoing<'_>) -> Result<Self::Wire, Error> {
        Ok((self.scope.get(), self.tokens.to_vec()))
    }

    fn unwire((scope, tokens): Self::Wire, _: &mut Incoming<'_>) -> Result<Self, Error> {
        Ok(Self {
            scope: ScopeKey::new(scope),
            tokens: tokens.into(),
        })
    }
}

pub(super) type TextTree =
    PTree<EntityId, TextEntry, Count, PagedTreeStore<EntityId, TextEntry, Count>>;

#[derive(Clone)]
pub(super) struct TextIndex {
    pub(super) field: usize,
    pub(super) policy: FieldPolicy,
    pub(super) documents: TextTree,
    corpus: Arc<OnceLock<ScopedCorpus>>,
}

impl TextIndex {
    pub(super) fn new(field: usize, policy: FieldPolicy, pages: &Pages) -> Result<Self, Error> {
        Ok(Self {
            field,
            policy,
            documents: PTree::new(PagedTreeStore::over(pages)),
            corpus: Arc::new(OnceLock::from(ScopedCorpus::new(policy)?)),
        })
    }

    /// The index over `documents`, its corpus built on first use.
    pub(super) fn reopened(field: usize, policy: FieldPolicy, documents: TextTree) -> Self {
        Self {
            field,
            policy,
            documents,
            corpus: Arc::new(OnceLock::new()),
        }
    }

    pub(super) fn update(
        &mut self,
        entity: EntityId,
        scope: ScopeKey,
        after: Option<&[Value]>,
    ) -> Result<(), Error> {
        let entry = match after.and_then(|fields| fields.get(self.field)) {
            Some(Value::Text(text)) => Some(TextEntry {
                scope,
                tokens: tokens(text).into(),
            }),
            _ => None,
        };
        self.documents = match &entry {
            Some(entry) => self.documents.insert(entity, entry.clone())?,
            None => self.documents.remove(&entity)?,
        };
        let corpus = self.corpus.get().map(|built| {
            let mut corpus = built.clone();
            let Ok(_) = corpus.remove(entity);
            if let Some(entry) = entry {
                let Ok(()) = corpus.upsert(document(entity, &entry));
            }
            corpus
        });
        self.corpus = Arc::new(corpus.map_or_else(OnceLock::new, OnceLock::from));
        Ok(())
    }

    pub(super) fn corpus(&self) -> Result<&ScopedCorpus, Error> {
        if let Some(corpus) = self.corpus.get() {
            return Ok(corpus);
        }
        let mut corpus = ScopedCorpus::new(self.policy)?;
        for entry in self.documents.iter() {
            let (entity, entry) = entry?;
            let Ok(()) = corpus.upsert(document(entity, &entry));
        }
        Ok(self.corpus.get_or_init(|| corpus))
    }
}

fn document(entity: EntityId, entry: &TextEntry) -> TextDocument {
    TextDocument::new(RowRef::new(entity, entry.scope), entry.tokens.iter())
}
