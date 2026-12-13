//! Exhaustion cannot be reached by iterating a production Home in a test.
use worth_id::{EntityId, TableId};
use worth_relational::{Error, LeaseState};
use worth_value::Timestamp;

fn principal(slot: u64) -> EntityId {
    EntityId::new(TableId::new(1), slot, 0)
}

#[path = "../../src/leases/transition.rs"]
mod transition;

#[test]
fn neither_generation_nor_revision_can_wrap_or_saturate() {
    let (subject, holder) = (principal(1), principal(2));
    let now = Timestamp::from_unix_micros(0);
    let until = Timestamp::from_unix_micros(1);
    let replace = |generation, revision| {
        let old = LeaseState {
            subject,
            holder,
            generation,
            term: 0,
            revision,
            released: true,
            expires_at: now,
        };
        transition::acquire(Some(old), subject, holder, Some(generation), now, until)
    };
    let last = replace(u64::MAX - 1, u64::MAX - 1).unwrap();
    assert_eq!((last.generation, last.revision), (u64::MAX, u64::MAX));
    assert_eq!(replace(u64::MAX, u64::MAX), Err(Error::LeaseChanged));
    assert_eq!(replace(1, u64::MAX), Err(Error::LeaseChanged));
    assert_eq!(transition::increment(u64::MAX), Err(Error::LeaseChanged));
}
