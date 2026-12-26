//! Which rows a draft's writer sees when its committed head lacks them.
use super::super::fixture::{self, labelled, ACTOR, NODE, SCOPE};
use super::*;

#[test]
fn a_merge_draft_sees_the_rows_its_source_created() {
    let w = World::new();
    let mut born = None;
    act_as(&w.home, (w.source, 84), |tx| {
        born = Some(tx.create(NODE, 0, worth_id::ScopeKey::DEFAULT)?);
        Ok(())
    })
    .unwrap();
    let (row, absent) = (born.unwrap(), EntityId::new(NODE, u64::MAX >> 8, 0));
    let _plan = w.plan_with(1, |tx| {
        assert!(tx.field_reader()?.visible(row)?);
        assert!(!tx.field_reader()?.visible(absent)?);
        tx.put(row, NOTE, vec![Value::Int(7)])
    });
}

#[test]
fn a_row_the_head_lacks_is_judged_by_the_scope_it_is_placed_in() {
    for (rights, seen) in [
        (&[Ability::Write][..], false),
        (&[Ability::Write, Ability::Read][..], true),
    ] {
        let home = fixture::home();
        fixture::admit(&home, principal(ACTOR), SCOPE, rights);
        let committed = labelled(&home, "committed", 1);
        let mut tx = home.begin(MAIN, Some(principal(ACTOR).into())).unwrap();
        let row = tx.create(NODE, 0, SCOPE).unwrap();
        for id in [row, committed] {
            assert_eq!(tx.field_reader().unwrap().visible(id).unwrap(), seen);
        }
    }
}
