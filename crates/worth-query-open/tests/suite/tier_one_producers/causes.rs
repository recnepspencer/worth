use super::*;
use crate::suite::one_job::SaveOnce;
use worth_query_ops::PinnedSnapshotOpsExt;
#[test]
fn causal_required_output_connects_a_memo_to_authored_inputs() {
    let (home, s) = sheet();
    let source = insert(&s, (3, 4));
    let out = insert(&s, (5, 6));
    let pin = s.pin().unwrap();
    let budget = worth_query_ops::CausalBudget {
        max_depth: 4,
        max_nodes: 8,
    };
    let asked = Measured {
        panel: source,
        shown_on: out,
    };
    home.save::<Measure>(&pin, asked).unwrap();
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
