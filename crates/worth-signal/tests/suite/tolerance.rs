//! A tolerance comparator holds back small changes from tolerant readers
//! only; exact readers see every change.

use worth_signal::{FreshNode, Graph};

use crate::{serial, set_inputs};

#[test]
fn drift_reaches_exact_readers_every_time_and_tolerant_readers_past_the_band() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let input = graph.add_input(0).expect("input");
    let level = graph
        .add(
            FreshNode::new(move |reads| Ok(*reads.get(input)?))
                .within(|anchor: &i64, next: &i64| (anchor - next).abs() < 5),
        )
        .expect("level");
    let exact = graph
        .add(FreshNode::new(move |reads| Ok(*reads.get(level)?)))
        .expect("exact");
    let tolerant = graph
        .add(FreshNode::new(move |reads| {
            Ok(*reads.get_within_tolerance(level)?)
        }))
        .expect("tolerant");
    graph.settle_eager(&serial()).expect("settle");

    for step in 1..=4 {
        set_inputs(&mut graph, step as u64, &[(input, step)]);
        let report = graph.settle_eager(&serial()).expect("settle");
        assert_eq!(report.changed(), [level, exact], "step {step}");
        assert_eq!(graph.peek(exact).expect("peek"), Some(&step));
        assert_eq!(graph.peek(tolerant).expect("peek"), Some(&0));
    }
    set_inputs(&mut graph, 5, &[(input, 5)]);
    let report = graph.settle_eager(&serial()).expect("settle");
    assert_eq!(report.changed(), [level, exact, tolerant]);
    assert_eq!(graph.peek(tolerant).expect("peek"), Some(&5));

    // The band is measured from the value tolerant readers last saw.
    set_inputs(&mut graph, 6, &[(input, 1)]);
    assert_eq!(
        graph.settle_eager(&serial()).expect("settle").changed(),
        [level, exact]
    );
    set_inputs(&mut graph, 7, &[(input, 0)]);
    assert_eq!(
        graph.settle_eager(&serial()).expect("settle").changed(),
        [level, exact, tolerant]
    );
}

#[test]
fn explanation_reports_exact_and_tolerant_change_stamps_apart() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let input = graph.add_input(0).expect("input");
    let level = graph
        .add(
            FreshNode::new(move |reads| Ok(*reads.get(input)?))
                .within(|anchor: &i64, next: &i64| (anchor - next).abs() < 5),
        )
        .expect("level");
    graph.settle_eager(&serial()).expect("settle");
    set_inputs(&mut graph, 1, &[(input, 2)]);
    graph.settle_eager(&serial()).expect("settle");

    let explained = graph.explain(level).expect("explain");
    assert_eq!(explained.changed_at, crate::stamp(1));
    assert_eq!(explained.tolerant_changed_at, worth_id::Stamp::ZERO);
}
