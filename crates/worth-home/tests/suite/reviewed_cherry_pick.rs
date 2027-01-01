//! A prepared pick cannot publish as another movement or through an action.
use super::fixture::{clock, open, LABEL, NOTE};
use super::reviewed_revert::{schema, seed, WHO};
use worth_home::{ForkNote, ReplayAs};
use worth_relational::{DurabilityPolicy, Error, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

#[test]
fn a_reviewed_pick_keeps_its_operation_and_both_references() {
    let home = open(&RamDisk::new(), schema(), &clock());
    let row = seed(&home);
    let source = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let by = ReplayAs {
        source,
        actor: WHO.into(),
    };
    let selected = home
        .act(source, |tx| tx.put(row, LABEL, vec![Value::Int(7)]))
        .unwrap()
        .1
        .commit()
        .unwrap();
    let review = || {
        home.review_cherry_pick(MAIN, selected, by)
            .unwrap()
            .inspect(&home, None)
            .unwrap()
    };
    let before = home.branch(MAIN).unwrap();
    let start = home.last_lsn();
    let shown = review();
    let value = shown.view(WHO).unwrap().get(row, LABEL).unwrap().unwrap();
    assert_eq!(value.fields()[0].value(), Some(&Value::Int(7)));
    assert!(matches!(
        shown.publish().into_result(),
        Err(Error::MergePlanChanged)
    ));
    assert!(matches!(
        home.land_revert(MAIN, WHO.into(), review()),
        Err(Error::MergePlanChanged)
    ));
    assert_eq!(home.last_lsn(), start);
    let stale = review();
    home.act(source, |tx| tx.put(row, NOTE, vec![Value::Int(9)]))
        .unwrap();
    let after = home.last_lsn();
    assert!(matches!(
        home.land_cherry_pick(MAIN, WHO.into(), stale),
        Err(Error::MergePlanChanged)
    ));
    assert_eq!(home.last_lsn(), after);
    assert_eq!(home.branch(MAIN).unwrap(), before);
    let shown = review();
    let landed = home.land_cherry_pick(MAIN, WHO.into(), shown).unwrap();
    assert!(landed.changed());
    let mut tx = home.begin(MAIN, None).unwrap();
    assert_eq!(tx.get(row, LABEL).unwrap(), Some(vec![Value::Int(7)]));
    assert_eq!(tx.get(row, NOTE).unwrap(), Some(vec![Value::Int(0)]));
}
