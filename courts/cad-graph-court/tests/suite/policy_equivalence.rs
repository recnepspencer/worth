//! §4.5 bug classes: the execution policy is not observable — serial and
//! automatic(2) and automatic(8) settlement commit the same bytes — and the
//! ordered index orders signed scalars by value, not by their encoding.

use cad_graph_court::{face_box, FACE, READER, SCOPE, TAG};
use worth_exec::ExecutionRequestPolicy;
use worth_relational::MAIN;
use worth_value::Value;

use super::court_home::Court;
use super::multi_branch_concurrency::{automatic, run};

#[test]
fn serial_and_automatic_settlement_commit_identical_histories() {
    let serial = run(ExecutionRequestPolicy::Serial);
    for workers in [2, 8] {
        let parallel = run(automatic(workers));
        assert_eq!(parallel.heads, serial.heads, "automatic({workers})");
        assert_eq!(parallel.merged, serial.merged, "automatic({workers})");
    }
}

#[test]
fn the_ordered_index_orders_negative_and_positive_tags_by_value() {
    let court = Court::new();
    let tags = [5_i64, -3, 0, i64::MIN, -1, 2, i64::MAX, -200, 1];
    let faces = court
        .home
        .act(MAIN, |tx| {
            tags.iter()
                .enumerate()
                .map(|(at, tag)| {
                    let face = tx.create(FACE, 1, SCOPE)?;
                    tx.put(face, TAG, vec![Value::Int(*tag)])?;
                    tx.put(face, cad_graph_court::BOUNDS, face_box(1, at))
                        .map(|_| face)
                })
                .collect::<Result<Vec<_>, _>>()
        })
        .unwrap()
        .0;
    let view = court.home.view(MAIN, READER, None).unwrap();
    let tag_of = |face| tags[faces.iter().position(|known| *known == face).unwrap()];
    let ordered: Vec<i64> = view
        .ordered(TAG, 0, &Value::Int(i64::MIN), &Value::Int(i64::MAX))
        .unwrap()
        .into_iter()
        .map(tag_of)
        .collect();
    let mut sorted = tags.to_vec();
    sorted.sort_unstable();
    assert_eq!(ordered, sorted);
    let window: Vec<i64> = view
        .ordered(TAG, 0, &Value::Int(-3), &Value::Int(1))
        .unwrap()
        .into_iter()
        .map(tag_of)
        .collect();
    assert_eq!(window, [-3, -1, 0, 1]);
}
