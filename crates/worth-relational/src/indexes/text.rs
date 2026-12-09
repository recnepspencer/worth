//! The scope-partitioned BM25 corpus over one text field. Ranking folds only
//! what the audience may see, before scoring and pruning (worth-authz).

use worth_authz::{FieldPolicy, RowRef, ScopedCorpus, TextDocument};
use worth_id::{EntityId, ScopeKey};
use worth_value::Value;

use crate::Error;

/// Lower-cased alphanumeric runs.
pub(crate) fn tokens(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_lowercase)
        .collect()
}

#[derive(Clone)]
pub(super) struct TextIndex {
    field: usize,
    corpus: ScopedCorpus,
}

impl TextIndex {
    pub(super) fn new(field: usize, policy: FieldPolicy) -> Result<Self, Error> {
        Ok(Self {
            field,
            corpus: ScopedCorpus::new(policy)?,
        })
    }

    pub(super) fn update(&mut self, entity: EntityId, scope: ScopeKey, after: Option<&[Value]>) {
        self.corpus.remove(entity);
        if let Some(Value::Text(text)) = after.and_then(|fields| fields.get(self.field)) {
            self.corpus
                .upsert(TextDocument::new(RowRef::new(entity, scope), tokens(text)));
        }
    }

    pub(super) fn corpus(&self) -> &ScopedCorpus {
        &self.corpus
    }
}
