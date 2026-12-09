//! Separation of duty: the principal acting must be someone other than the
//! actor recorded on what it acts on.

use worth_id::EntityId;

use crate::Error;

/// Admits `acting` only when an actor is recorded and it is a different
/// principal: a missing record refuses rather than passing vacuously, and
/// identity is the full generational [`EntityId`], so a principal reusing a
/// retired slot is still someone else.
pub fn require_distinct_recorded_actor(
    acting: EntityId,
    recorded: Option<EntityId>,
) -> Result<(), Error> {
    match recorded {
        None => Err(Error::RecordedActorMissing { acting }),
        Some(recorded) if recorded == acting => Err(Error::ActorNotDistinct { principal: acting }),
        Some(_) => Ok(()),
    }
}
