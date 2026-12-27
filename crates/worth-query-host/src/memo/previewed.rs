//! What released previews computed, with the rows each was computed on, for a
//! later preview or the landing to adopt where its reads compare equal. In
//! memory alone: a preview nobody lands leaves nothing to retire.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_id::EntityId;
use worth_query_decl::ProducerDecl;
use worth_relational::{ReadView, ReadingKey};

use super::stored::MemoBinding;
use super::{Cached, MemoStore, Reservation};

/// Each preview keeps its whole root reachable, whatever its answers weigh.
const KEPT: usize = 8;

/// One answer of a preview, charged to the resident budget while any
/// preview keeps it.
pub(crate) struct Answer {
    pub(crate) cached: Arc<Cached>,
    pub(crate) decl: ProducerDecl,
    /// The durable slot it is saved in once a persisted reading adopts it.
    pub(crate) binding: MemoBinding,
    pub(crate) output: Option<(EntityId, usize)>,
    /// What it demanded: adopting it adopts these too, as computing it would
    /// have left them.
    pub(crate) children: Answers,
    pub(crate) _charge: Reservation,
}

pub(crate) type Answers = BTreeMap<ReadingKey, Arc<Answer>>;

/// Adds `answer` and everything below it.
pub(crate) fn include(answers: &mut Answers, key: ReadingKey, answer: &Arc<Answer>) {
    let held = answers.insert(key, answer.clone());
    if held.is_none_or(|held| !Arc::ptr_eq(&held, answer)) {
        for (key, child) in &answer.children {
            include(answers, *key, child);
        }
    }
}

struct Previewed {
    basis: Arc<ReadView>,
    answers: Answers,
    used: u64,
}

/// The kept previews, the one used least recently first.
#[derive(Default)]
pub(super) struct Previews(Vec<Previewed>);

impl Previews {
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
        if self.previews.0.len() >= KEPT {
            self.previews.evict(None);
        }
        let used = self.touch();
        self.previews.0.push(Previewed {
            basis: Arc::new(basis),
            answers,
            used,
        });
    }

    /// Every kept answer to `key` with the rows it was computed on, the
    /// preview used last first.
    pub(crate) fn previewed(&mut self, key: &ReadingKey) -> Vec<(Arc<ReadView>, Arc<Answer>)> {
        let used = self.touch();
        let mut found = Vec::new();
        for kept in self.previews.0.iter_mut().rev() {
            if let Some(answer) = kept.answers.get(key) {
                kept.used = used;
                found.push((kept.basis.clone(), answer.clone()));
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
