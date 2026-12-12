//! Compare and advance the counters independently of row storage. Both
//! counters must advance or the previous grant remains authoritative.

use worth_id::EntityId;
use worth_value::Timestamp;

use super::{Error, LeaseState};

pub(super) fn increment(counter: u64) -> Result<u64, Error> {
    counter.checked_add(1).ok_or(Error::LeaseChanged)
}

pub(super) fn acquire(
    old: Option<LeaseState>,
    subject: EntityId,
    holder: EntityId,
    prior: Option<u64>,
    now: Timestamp,
    expires_at: Timestamp,
) -> Result<LeaseState, Error> {
    if prior != old.map(|row| row.generation)
        || old.is_some_and(|row| !row.released && now < row.expires_at)
    {
        return Err(Error::LeaseChanged);
    }
    Ok(LeaseState {
        subject,
        holder,
        generation: increment(prior.unwrap_or(0))?,
        term: 0,
        expires_at,
        revision: increment(old.map_or(0, |row| row.revision))?,
        released: false,
    })
}
