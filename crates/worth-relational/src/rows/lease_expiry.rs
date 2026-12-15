//! A durable entry per (deadline, subject), ordered by deadline. The next
//! wake is one successor seek in that index, warm or cold alike, and a
//! root keeps the interval that seek answered until a deadline changes.

use std::sync::{Arc, Mutex, OnceLock};

use worth_id::{EntityId, TableId};
use worth_value::Timestamp;

use super::{RowChange, RowKey, RowSpace, Scope, SystemCluster, NO_ITEM, PRESENCE};
use crate::Error;

fn ordered(at: Timestamp) -> u64 {
    at.unix_micros().cast_unsigned() ^ (1 << 63)
}

fn timestamp(slot: u64) -> Timestamp {
    Timestamp::from_unix_micros((slot ^ (1 << 63)).cast_signed())
}

pub(crate) fn expiry_key(at: Timestamp, subject: EntityId) -> RowKey {
    let instant = EntityId::new(TableId::new(0), ordered(at), 0);
    RowKey::system(SystemCluster::LeaseExpiries, instant, PRESENCE).with_item(subject)
}

/// The interval answered by the last successor seek. Clones of one root
/// share it; a space that never asks for a wake never allocates it.
#[derive(Clone, Default)]
pub(super) struct LeaseWake(OnceLock<Arc<Mutex<Option<Window>>>>);

#[derive(Clone, Copy)]
struct Window {
    from: Timestamp,
    next: Option<Timestamp>,
}

impl LeaseWake {
    /// Forgets the interval once a batch adds or removes a deadline.
    pub(super) fn apply(&mut self, changes: &[RowChange]) {
        if changes.iter().any(|change| {
            change.key.cluster() == SystemCluster::LeaseExpiries.id()
                && change.before.is_some() != change.after.is_some()
        }) {
            self.0 = OnceLock::new();
        }
    }

    /// The cached answer while `now` lies in the interval, else `seek`'s.
    fn answer(
        &self,
        now: Timestamp,
        seek: impl FnOnce() -> Result<Option<Timestamp>, Error>,
    ) -> Result<Option<Timestamp>, Error> {
        let cached = self.0.get_or_init(Arc::default);
        let mut window = cached.lock().map_err(|_| Error::Poisoned)?;
        if let Some(hit) = *window
            && now >= hit.from
            && hit.next.is_none_or(|next| now < next)
        {
            return Ok(hit.next);
        }
        let next = seek()?;
        *window = Some(Window { from: now, next });
        Ok(next)
    }
}

impl RowSpace {
    /// The first lease deadline after `now`: one successor seek in the
    /// durable index, which is ordered by `(deadline, subject)`.
    pub fn lease_expiry(&self, now: Timestamp) -> Result<Option<Timestamp>, Error> {
        let Some(start) = ordered(now).checked_add(1) else {
            return Ok(None);
        };
        self.1.answer(now, || {
            let low = expiry_key(timestamp(start), NO_ITEM);
            let high = *RowKey::cluster_range(Scope::Home, SystemCluster::LeaseExpiries.id()).end();
            let mut next = None;
            self.scan_while(&(low..=high), |key, _| {
                next = Some(timestamp(key.entity().slot()));
                Ok(false)
            })?;
            Ok(next)
        })
    }
}
