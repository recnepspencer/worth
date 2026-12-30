//! What released previews computed, with the rows each was computed on, for a
//! later preview or the landing to adopt where its reads compare equal. In
//! memory alone: a preview nobody lands leaves nothing to retire.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_relational::{ReadView, ReadingKey};

use super::{Cached, MemoStore, Reservation};

/// One answer of a preview, charged to the resident budget while any
/// preview keeps it.
pub(crate) struct Answer {
    pub(crate) cached: Arc<Cached>,
    pub(crate) _charge: Reservation,
}

pub(crate) type Answers = BTreeMap<ReadingKey, Arc<Answer>>;

struct Previewed {
    basis: Arc<ReadView>,
    answers: Arc<Answers>,
    used: u64,
}

/// The kept previews, the one used least recently first.
#[derive(Default)]
pub(super) struct Previews(Vec<Previewed>);

impl Previews {
    /// The entries' places they hold.
    pub(super) fn held(&self) -> usize {
        self.0.iter().map(|kept| kept.answers.len()).sum()
    }

    /// Lets go of the first, unless the oldest `resident` was used before it.
    pub(super) fn evict(&mut self, resident: Option<u64>) -> bool {
        let first = self.0.first().map(|kept| kept.used);
        let evicts = first.is_some_and(|used| resident.is_none_or(|resident| used < resident));
        if evicts {
            self.0.remove(0);
        }
        evicts
    }
}

impl MemoStore {
    /// Keeps the `answers` a released preview computed on `basis`.
    pub(crate) fn keep_preview(&mut self, basis: ReadView, answers: Answers) {
        let limit = self.budget.max_previews();
        if limit == 0 {
            return;
        }
        if self.previews.0.len() >= limit {
            self.previews.evict(None);
        }
        let used = self.touch();
        self.previews.0.push(Previewed {
            basis: Arc::new(basis),
            answers: Arc::new(answers),
            used,
        });
    }

    /// What every preview that answered `key` keeps, with the rows it was
    /// computed on, the one used last first.
    pub(crate) fn previewed(&mut self, key: &ReadingKey) -> Vec<(Arc<ReadView>, Arc<Answers>)> {
        let used = self.touch();
        let mut found = Vec::new();
        for kept in self.previews.0.iter_mut().rev() {
            if kept.answers.contains_key(key) {
                kept.used = used;
                found.push((kept.basis.clone(), kept.answers.clone()));
            }
        }
        self.previews.0.sort_by_key(|kept| kept.used);
        found
    }

    /// Lets go of every kept preview, and of the storage its root pins.
    pub(crate) fn forget_previews(&mut self) {
        self.previews = Previews::default();
    }
}
