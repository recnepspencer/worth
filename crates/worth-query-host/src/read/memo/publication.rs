//! A demand owns its unpublished results until its typed ancestors release.
//! Child flights settle without output: keeping their leaders across a
//! callback would deadlock repeated demands and ordered workers.
use std::collections::BTreeMap;
use std::sync::Arc;

use super::{persisted::Saves, Cached};
use worth_exec::{Due, Dues};

type Key = [u8; 32];

#[derive(Default)]
pub(super) struct Pending {
    reservations: BTreeMap<worth_relational::ReadingKey, crate::memo::Reservation>,
    pub(super) saves: Saves,
    pub(super) resident: BTreeMap<worth_relational::ReadingKey, Arc<Cached>>,
    pub(super) charges: Vec<((Key, u64), Option<Due>)>,
    /// What this demand leaves a preview to keep.
    pub(super) previewed: crate::memo::Answers,
}

impl Pending {
    pub(super) fn reserve(
        &mut self,
        pinned: &super::Pinned,
        key: worth_relational::ReadingKey,
        value: &Cached,
        recording: &mut crate::memo::Recording,
    ) -> Result<bool, crate::Error> {
        let Some(slot) =
            pinned
                .core
                .memo
                .lock()?
                .reserve(value.units(), value.answer_bytes(), recording)
        else {
            return Ok(false);
        };
        self.reservations.insert(key, slot);
        Ok(true)
    }

    pub(super) fn merge(&mut self, other: Self) {
        self.reservations.extend(other.reservations);
        self.saves.merge(other.saves);
        self.resident.extend(other.resident);
        self.charges.extend(other.charges);
        self.previewed.extend(other.previewed);
    }

    pub(super) fn released(mut self, dues: &Dues) -> crate::memo::Staged {
        for (publication, due) in self.charges {
            dues.published(publication, due);
        }
        // Move each charge with its value until the store lock is held.
        self.resident
            .into_iter()
            .filter_map(|(key, value)| {
                self.reservations
                    .remove(&key)
                    .map(|slot| (key, (value, slot)))
            })
            .collect()
    }
}
