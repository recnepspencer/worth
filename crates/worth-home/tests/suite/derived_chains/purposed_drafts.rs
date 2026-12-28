//! An action begun for a reader settles for that reader and purpose, without
//! being told: what one purpose settled is no answer for another.
use super::*;
use worth_authz::{Ability, PurposeId};
use worth_exec::ExecutionRequestPolicy;
use worth_relational::{settle_unsealed, Reader};

const WHO: EntityId = super::super::fixture::principal(1);

#[test]
fn an_action_takes_up_only_what_was_settled_for_its_own_reader_and_purpose() {
    let home = chain_home_on(&RamDisk::new(), |_| {});
    let links = chain(&home, 2);
    super::super::fixture::admit(&home, WHO, SCOPE, &[Ability::Read, Ability::Write]);
    let reading = |purpose| Reader::new(WHO).for_purpose(Some(PurposeId::new(purpose)));
    let begin = |reader: Option<Reader>| home.begin(MAIN, reader).unwrap();
    let mut first = begin(Some(reading(1)));
    first.put(links[0], VALUE, int(5)).unwrap();
    settle_unsealed(&mut first, ExecutionRequestPolicy::Serial).unwrap();
    let settled = first.rehearsal().unwrap();

    for other in [Some(reading(2)), Some(Reader::new(WHO)), None] {
        assert!(!begin(other).offer(settled.clone()), "{other:?}");
    }
    assert!(begin(Some(reading(1))).offer(settled.clone()));
    assert_eq!(settled.reader(), Some(reading(1)));

    // Nor can the action be turned to another purpose, or to no reader.
    let mut tx = begin(Some(reading(2)));
    for other in [Some(reading(1)), None] {
        assert!(tx.settle_for(other).is_err(), "{other:?}");
        assert!(!tx.offer(settled.clone()));
    }
}
