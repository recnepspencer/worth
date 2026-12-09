//! Separation of duty compares the acting principal with a recorded actor
//! that must be present: a missing record never passes.

use worth_authz::{require_distinct_recorded_actor, Error};
use worth_id::{EntityId, TableId};

use super::world::principal;

#[test]
fn a_missing_recorded_actor_never_passes() {
    assert_eq!(
        require_distinct_recorded_actor(principal(1), None),
        Err(Error::RecordedActorMissing {
            acting: principal(1)
        })
    );
}

#[test]
fn the_recorded_actor_cannot_act_on_its_own_record() {
    assert_eq!(
        require_distinct_recorded_actor(principal(1), Some(principal(1))),
        Err(Error::ActorNotDistinct {
            principal: principal(1)
        })
    );
    assert_eq!(
        require_distinct_recorded_actor(principal(2), Some(principal(1))),
        Ok(())
    );
}

#[test]
fn a_later_generation_of_the_same_slot_is_another_principal() {
    let retired = EntityId::new(TableId::new(100), 7, 0);
    let reissued = EntityId::new(TableId::new(100), 7, 1);
    assert_eq!(
        require_distinct_recorded_actor(reissued, Some(retired)),
        Ok(())
    );
}
