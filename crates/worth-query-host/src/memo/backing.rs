//! A durable slot can be replaced by another branch or an older resident
//! version can outlive its disk row. Only the last confirmed identity for a
//! binding can skip a save. Forgetting a confirmation merely costs a lookup.
use super::{stored::MemoBinding, Cached};
use std::collections::BTreeMap;
use std::sync::{Arc, Weak};
use worth_id::CommitId;

pub(crate) struct Backing {
    slots: BTreeMap<MemoBinding, (Weak<worth_home::MemoResidency>, Option<CommitId>)>,
    limit: usize,
    pub(crate) revision: u64,
    pub(crate) retirement: u64,
}

impl Backing {
    pub(super) fn new(entries: usize) -> Self {
        Self {
            slots: BTreeMap::new(),
            limit: entries.saturating_mul(2),
            revision: 0,
            retirement: 0,
        }
    }

    pub(crate) fn retired(&mut self) {
        self.slots.clear();
        self.revision += 1;
        self.retirement += 1;
    }

    pub(crate) fn covers(&self, binding: MemoBinding, cached: &Cached, at: CommitId) -> bool {
        self.slots.get(&binding).is_some_and(|(id, only)| {
            id.upgrade()
                .is_some_and(|token| Arc::ptr_eq(&token, &cached.identity))
                && only.is_none_or(|commit| commit == at)
        })
    }

    pub(crate) fn confirm(
        &mut self,
        binding: MemoBinding,
        cached: &Cached,
        only: Option<CommitId>,
    ) {
        if self.slots.len() >= self.limit {
            self.slots.retain(|_, (id, _)| id.strong_count() != 0);
            if self.slots.len() >= self.limit {
                self.slots.pop_first();
            }
        }
        self.slots
            .insert(binding, (Arc::downgrade(&cached.identity), only));
    }

    pub(crate) fn written(&mut self, binding: MemoBinding, cached: &Cached, retirement: u64) {
        self.revision += 1;
        if self.retirement == retirement {
            self.confirm(binding, cached, None);
        } else {
            self.slots.remove(&binding);
        }
    }
}
