//! Conformance with the Lean model in `proofs/lean/signal_equiv`: the
//! branch-switch scenario, its commits and its expected outputs are parsed
//! from the model file and replayed through the production graph.

use worth_signal::{FreshNode, Graph};

use crate::{serial, set_inputs};

const MODEL: &str = include_str!("../../../../proofs/lean/signal_equiv/SignalEquiv.lean");

/// The text of the Lean definition `name`, up to the next blank line.
fn definition(name: &str) -> &'static str {
    let start = MODEL
        .find(&format!("def {name}"))
        .unwrap_or_else(|| panic!("model defines {name}"));
    let body = &MODEL[start..];
    &body[..body.find("\n\n").unwrap_or(body.len())]
}

fn numbers(text: &str) -> Vec<i64> {
    text.split(|c: char| !c.is_ascii_digit())
        .filter(|run| !run.is_empty())
        .map(|run| run.parse().expect("number"))
        .collect()
}

/// Each commit's `[flag, x, y]` inputs, from `inputsOf flag x y` in `steps`.
fn steps() -> Vec<[i64; 3]> {
    definition("steps")
        .split("inputsOf")
        .skip(1)
        .map(|step| {
            let values = numbers(&step[..step.find(',').expect("inputs end")]);
            [values[0], values[1], values[2]]
        })
        .collect()
}

#[test]
fn branch_switch_replay_matches_the_lean_model_vector() {
    let expected: Vec<i64> = numbers(
        definition("branchSwitchVector")
            .split(":=")
            .nth(1)
            .expect("vector body"),
    );
    let steps = steps();
    assert_eq!(steps.len(), 3, "the model's commits were not all parsed");

    let mut graph: Graph<u64, i64> = Graph::new();
    let flag = graph.add_input(1).expect("flag");
    let x = graph.add_input(7).expect("x");
    let y = graph.add_input(7).expect("y");
    let chosen = graph
        .add(FreshNode::new(move |reads| {
            if *reads.get(flag)? == 1 {
                Ok(*reads.get(x)?)
            } else {
                Ok(*reads.get(y)?)
            }
        }))
        .expect("chosen");
    let below = graph
        .add(FreshNode::new(move |reads| Ok(reads.get(chosen)? * 10)))
        .expect("below");
    graph.settle_eager(&serial()).expect("settle");

    let mut observed = vec![
        *graph.peek(chosen).expect("peek").expect("value"),
        *graph.peek(below).expect("peek").expect("value"),
    ];
    for (seq, [f, a, b]) in steps.into_iter().enumerate() {
        set_inputs(&mut graph, seq as u64 + 1, &[(flag, f), (x, a), (y, b)]);
        graph.settle_eager(&serial()).expect("settle");
        observed.push(*graph.peek(chosen).expect("peek").expect("value"));
        observed.push(*graph.peek(below).expect("peek").expect("value"));
    }
    assert_eq!(observed, expected);
}
