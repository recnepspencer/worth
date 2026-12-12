//! A durable entry per (deadline, subject) and a resident projection of
//! deadline multiplicities. Both follow Home rows through the same batch
//! application, including WAL replay. A cold checkpoint seeks directly in
//! the durable index without rebuilding the projection from a scan.

use std::collections::BTreeMap;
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

/// Eight radix levels, at most 256 children each. Every edit copies only
/// its path. A leaf counts subjects so releasing one tie preserves others.
#[derive(Clone, Default)]
pub(super) struct Deadlines {
    children: BTreeMap<u8, Arc<Deadlines>>,
    count: u64,
}

impl Deadlines {
    fn edit(&mut self, key: &[u8], add: bool) -> Result<(), Error> {
        if let Some((byte, rest)) = key.split_first() {
            let child = Arc::make_mut(self.children.entry(*byte).or_default());
            child.edit(rest, add)?;
            if child.children.is_empty() && child.count == 0 {
                self.children.remove(byte);
            }
        } else {
            self.count = match add {
                true => self.count.checked_add(1),
                false => self.count.checked_sub(1),
            }
            .ok_or(Error::Corrupt("lease expiry multiplicity"))?;
        }
        Ok(())
    }

    /// At most one path along the bound and one to the next minimum.
    fn first(&self, low: &[u8], prefix: u64) -> Option<u64> {
        let Some((&byte, rest)) = low.split_first() else {
            return (self.count != 0).then_some(prefix);
        };
        let append = |digit| (prefix << 8) | u64::from(digit);
        if let Some(equal) = self.children.get(&byte)
            && let Some(found) = equal.first(rest, append(byte))
        {
            return Some(found);
        }
        let (&digit, higher) = self.children.range(byte.checked_add(1)?..).next()?;
        higher.minimum(append(digit))
    }

    fn minimum(&self, prefix: u64) -> Option<u64> {
        if self.count != 0 {
            return Some(prefix);
        }
        let (&digit, child) = self.children.first_key_value()?;
        child.minimum((prefix << 8) | u64::from(digit))
    }
}

/// Cold roots cache exactly the interval answered by a successor seek.
/// Branch trees never allocate a wake projection.
#[derive(Clone)]
pub(super) enum LeaseWake {
    Resident(Option<Arc<Deadlines>>),
    Cold(OnceLock<Arc<Mutex<Option<Window>>>>),
}

#[derive(Clone, Copy)]
pub(super) struct Window {
    from: Timestamp,
    next: Option<Timestamp>,
}

impl LeaseWake {
    pub(super) fn apply(&mut self, changes: &[RowChange]) -> Result<(), Error> {
        for change in changes {
            if change.key.cluster() != SystemCluster::LeaseExpiries.id()
                || change.before.is_some() == change.after.is_some()
            {
                continue;
            }
            match self {
                Self::Resident(root) => {
                    let deadlines = Arc::make_mut(root.get_or_insert_with(Arc::default));
                    let key = change.key.entity().slot().to_be_bytes();
                    deadlines.edit(&key, change.after.is_some())?;
                }
                Self::Cold(cached) => {
                    *cached = OnceLock::new();
                    break;
                }
            }
        }
        Ok(())
    }
}

impl RowSpace {
    pub(crate) fn lease_expiry(&self, now: Timestamp) -> Result<Option<Timestamp>, Error> {
        let Some(start) = ordered(now).checked_add(1) else {
            return Ok(None);
        };
        let cached = match &self.1 {
            LeaseWake::Resident(root) => {
                return Ok(root
                    .as_ref()
                    .and_then(|dates| dates.first(&start.to_be_bytes(), 0))
                    .map(timestamp));
            }
            LeaseWake::Cold(cached) => cached.get_or_init(Arc::default),
        };
        let mut window = cached.lock().map_err(|_| Error::Poisoned)?;
        if let Some(hit) = *window
            && now >= hit.from
            && hit.next.is_none_or(|next| now < next)
        {
            return Ok(hit.next);
        }
        let low = expiry_key(timestamp(start), NO_ITEM);
        let high = *RowKey::cluster_range(Scope::Home, SystemCluster::LeaseExpiries.id()).end();
        let mut next = None;
        self.scan_while(&(low..=high), |key, _| {
            next = Some(timestamp(key.entity().slot()));
            Ok(false)
        })?;
        *window = Some(Window { from: now, next });
        Ok(next)
    }
}
