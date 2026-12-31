//! A name that ends as its warehouse moves is disclosed where the warehouse
//! went, like the parcels that remain.
use super::*;
use crate::suite::fixture::{grant, EDITED_ELSEWHERE, SCOPE};
use worth_query_decl::Rights;
use worth_query_host::{Grant, GrantTarget};

#[test]
fn names_that_end_during_a_move_follow_the_warehouse() {
    let w = setup(&RamDisk::new(), &["w=first v=second", "", ""]);
    let (whole, gone) = (w.name(0, "w"), w.name(0, "v"));
    let there = EDITED_ELSEWHERE[0];
    let who = w.s.principal();
    grant(&w.home, ("move", who), OWNER, GrantTarget::Scope(there));
    let mut ops = vec![ArrangeOp::MoveWarehouseScope {
        warehouse: w.warehouse,
        scope: there.get(),
    }];
    for (shelf, plan) in [(0, ""), (1, "a<w#1"), (2, "b<w#2")] {
        ops.push(ArrangeOp::SetShelfParcels {
            shelf: w.shelves[shelf],
            parcels: text(plan),
        });
    }
    w.s.act(Run::fresh(Arrange {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    }))
    .and_then(Acted::executed)
    .unwrap();

    let old = GrantTarget::Scope(SCOPE);
    let deny = Grant::deny(
        worth_query_host::grant_named(b"left"),
        who,
        Rights::of(VIEWER),
        old,
    );
    w.home.govern(|tx| tx.grant(&deny)).unwrap();
    assert_eq!(w.now(whole), ["1/a", "2/b"]);
    assert!(w.now(gone).is_empty());
}
