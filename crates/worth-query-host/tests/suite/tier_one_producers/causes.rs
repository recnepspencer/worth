use super::*;
use crate::suite::one_job::PersistOnce;
#[test]
fn causal_required_output_connects_a_memo_to_authored_inputs() {
    let (home, s) = sheet();
    let source = insert(&s, (3, 4));
    let out = insert(&s, (5, 6));
    let pin = s.pin().unwrap();
    let budget = worth_query_host::CausalBudget {
        max_depth: 4,
        max_nodes: 8,
    };
    home.save::<Measure>(
        &pin,
        worth_query_host::Reading::for_rows(b"area", &[source.id()]).publishes(out, Panel::COST),
        |r, _| Ok(r.produced::<Area, _>(source)?.unwrap()),
    )
    .unwrap();
    let forward = pin.impact(source, Panel::WIDTH, budget).unwrap();
    let tree = pin.why_derived(out, Panel::COST, budget).unwrap().unwrap();
    assert_eq!(forward.derived, [tree.root], "{tree:?}");
    assert!(tree
        .edges
        .contains(&(tree.root, (source.id(), Panel::WIDTH.id()))));
    assert!(tree
        .edges
        .contains(&(tree.root, (source.id(), Panel::HEIGHT.id()))));
}
