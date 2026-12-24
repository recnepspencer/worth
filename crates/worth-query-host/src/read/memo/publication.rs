//! A demand owns its unpublished results until its typed ancestors release.
//! Child flights settle without output: keeping their leaders across a
//! callback would deadlock repeated demands and ordered workers.
use std::collections::BTreeMap;
use std::sync::Arc;

use super::{dues::Due, persisted::Saves, Cached, Dues};

type Key = [u8; 32];

#[derive(Default)]
pub(super) struct Pending {
    pub(super) saves: Saves,
    pub(super) resident: BTreeMap<Key, Arc<Cached>>,
    pub(super) charges: Vec<((Key, u64), Option<Due>)>,
}

impl Pending {
    pub(super) fn merge(&mut self, other: Self) {
        self.saves.merge(other.saves);
        self.resident.extend(other.resident);
        self.charges.extend(other.charges);
    }

    pub(super) fn released(self, dues: &Dues) -> BTreeMap<Key, Arc<Cached>> {
        for (publication, due) in self.charges {
            dues.published(publication, due);
        }
        self.resident
    }
}
