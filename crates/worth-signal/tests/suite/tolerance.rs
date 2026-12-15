//! A tolerance comparator moves a node's tolerant change stamp only past
//! its band; its exact stamp moves on every change.

use worth_signal::{Graph, Signal};

use crate::{serial, set_inputs};

#[test]
fn explanation_reports_exact_and_tolerant_change_stamps_apart() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let input = graph.add_input(0).expect("input");
    let level = graph
        .add(
            Signal::derive(move |reads| Ok(*reads.get(input)?))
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
