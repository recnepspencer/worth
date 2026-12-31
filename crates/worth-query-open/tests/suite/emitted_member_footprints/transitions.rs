//! Each way an emitted member can change under its reader. The reader at
//! position 2 hosts on a stud the members at positions 0 and 1 publish.
use super::*;
use worth_query_ops::OpsCommittedExt;

fn waves(receipt: Committed) -> usize {
    receipt.derived().dag_waves
}

/// Members at positions 0 and 1 and a reader hosting on stud `a`.
fn hosted(plans: [&str; 2]) -> (World, EntityRef<Stud>) {
    let w = setup(&RamDisk::new(), &[plans[0], plans[1], ""]);
    let stud = w.stud("a");
    w.edit(&[(2, Edit::Host(Some(stud)))]).unwrap();
    (w, stud)
}

#[test]
fn a_stud_edited_with_its_reader_publishes_first() {
    let (w, _) = hosted(["a:5=s", ""]);
    assert_eq!(w.output(2), 5);
    let receipt = w.edit(&[(0, Edit::Plan("a:6=s")), (2, Edit::Bias(10))]);
    assert_eq!(waves(receipt.unwrap()), 2);
    assert_eq!(w.output(2), 16);
}

#[test]
fn a_stud_moving_within_its_publisher_keeps_ordering_its_reader() {
    let (w, stud) = hosted(["b:1=t a:5=s", ""]);
    // The stud keeps its id and publisher while it moves past another.
    let receipt = w.edit(&[(0, Edit::Plan("b:1=t a:0=s")), (2, Edit::Bias(10))]);
    assert_eq!(waves(receipt.unwrap()), 2);
    assert_eq!(w.stud("a"), stud);
    assert_eq!(w.output(2), 10);
    let receipt = w.edit(&[(0, Edit::Plan("b:1=t a:7=s")), (2, Edit::Bias(20))]);
    assert_eq!(waves(receipt.unwrap()), 2);
    assert_eq!(w.stud("a"), stud);
    assert_eq!(w.output(2), 27);
}

#[test]
fn a_retracted_stud_leaves_its_reader_waiting_on_every_earlier_member() {
    let (w, _) = hosted(["a:5=s", ""]);
    w.edit(&[(0, Edit::Plan(""))]).unwrap();
    assert_eq!(w.output(2), 0);
    assert!(w.live().is_empty());
    // Any earlier member may publish the stud again.
    let receipt = w.edit(&[(1, Edit::Plan("c:1=c")), (2, Edit::Bias(10))]);
    assert_eq!(waves(receipt.unwrap()), 2);
    assert_eq!(w.output(2), 10);
}

#[test]
fn a_stud_that_disappears_and_returns_orders_its_reader_again() {
    let (w, stud) = hosted(["a:5=s", ""]);
    w.edit(&[(0, Edit::Plan(""))]).unwrap();
    // Restored by its birth on the other member, with the reader edited.
    let receipt = w.edit(&[(1, Edit::Plan("a:8=s")), (2, Edit::Bias(10))]);
    assert_eq!(waves(receipt.unwrap()), 2);
    assert_eq!(w.stud("a"), stud);
    assert_eq!(w.output(2), 18);
    let receipt = w.edit(&[(1, Edit::Plan("a:9=s")), (2, Edit::Bias(20))]);
    assert_eq!(waves(receipt.unwrap()), 2);
    assert_eq!(w.output(2), 29);
}

#[test]
fn a_stud_handed_over_under_a_clean_reader_moves_its_edge_to_the_new_publisher() {
    let (w, stud) = hosted(["a:5=s", ""]);
    // The reader names the stud without reading it, so it stays clean
    // while only its stud changes hands.
    w.edit(&[(2, Edit::Blind(true))]).unwrap();
    for (at, plan) in [(0, ""), (1, "a:7=s")] {
        let receipt = w.edit(&[(at, Edit::Plan(plan))]).unwrap();
        assert_eq!(receipt.derived().dag_nodes_executed, 1);
    }
    assert_eq!(w.stud("a"), stud);
    assert_eq!(w.output(2), 0);
    // The old publisher no longer orders the reader.
    let receipt = w.edit(&[(0, Edit::Plan("z:1=z")), (2, Edit::Bias(10))]);
    assert_eq!(waves(receipt.unwrap()), 1);
    // The new one does.
    let receipt = w.edit(&[(1, Edit::Plan("a:8=s")), (2, Edit::Bias(20))]);
    assert_eq!(waves(receipt.unwrap()), 2);
    w.edit(&[(2, Edit::Blind(false))]).unwrap();
    assert_eq!(w.output(2), 28);
}

#[test]
fn a_reader_rehosting_in_the_commit_that_edits_both_studs_plans_both_images() {
    let (w, _) = hosted(["a:5=s", "b:3=t"]);
    let other = w.stud("b");
    let receipt = w.edit(&[
        (0, Edit::Plan("a:6=s")),
        (1, Edit::Plan("b:4=t")),
        (2, Edit::Host(Some(other))),
    ]);
    assert_eq!(waves(receipt.unwrap()), 2);
    assert_eq!(w.output(2), 4);
    // Rehosting onto a clean publisher, the prior image still orders the
    // reader behind its old one, edited in the same commit.
    let first = w.stud("a");
    let receipt = w.edit(&[(1, Edit::Plan("b:9=t")), (2, Edit::Host(Some(first)))]);
    assert_eq!(waves(receipt.unwrap()), 2);
    assert_eq!(w.output(2), 6);
    // From then on the old publisher no longer orders it.
    let receipt = w.edit(&[(1, Edit::Plan("b:10=t")), (2, Edit::Bias(1))]);
    assert_eq!(waves(receipt.unwrap()), 1);
    assert_eq!(w.output(2), 7);
}
