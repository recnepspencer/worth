use worth_exec::ExecutionStop;
use worth_relational::{report_refusal, RefusalReport, Stop};

#[test]
fn author_visibility_and_fault_order_replay_the_proved_vector() {
    let model =
        include_str!("../../../../proofs/lean/composition/stopped_attempt/StoppedAttempt.lean");
    let proved = model
        .split_once("def refusalVector : List Nat := [")
        .unwrap()
        .1
        .split_once(']')
        .unwrap()
        .0
        .split(", ")
        .map(|n| n.parse::<u32>().unwrap());
    let execution = Some(Stop::Execution(ExecutionStop::Cancelled));
    let storage = Some(Stop::Storage);
    let run = |held, observed, upstream, allowed| match report_refusal(
        held,
        observed,
        22,
        upstream,
        |author| author == allowed,
    ) {
        RefusalReport::ReleaseUnavailable => 0,
        RefusalReport::Decode(author) => author,
        RefusalReport::Stopped(Stop::Execution(ExecutionStop::Cancelled)) => 1,
        RefusalReport::Stopped(Stop::Storage) => 2,
        RefusalReport::Stopped(other) => panic!("unexpected stop {other:?}"),
    };
    let actual = [
        run(None, None, Some(11), 22),
        run(None, None, Some(33), 22),
        run(None, None, Some(11), 11),
        run(None, None, None, 22),
        run(execution, storage, Some(11), 11),
        run(storage, execution, None, 22),
        run(None, storage, None, 22),
    ];
    assert_eq!(actual.as_slice(), proved.collect::<Vec<_>>());
}

#[test]
fn the_author_and_subject_control_decode_even_through_a_visible_reader() {
    let author = ("supplier", 3);
    let reader = ("customer", 4);
    for hidden in [author, ("supplier", 5)] {
        let result =
            report_refusal::<_, Stop, _>(None, None, reader, Some(hidden), |id| id == reader);
        assert_eq!(result, RefusalReport::ReleaseUnavailable);
    }
    let result = report_refusal::<_, Stop, _>(None, None, reader, Some(author), |id| id == author);
    assert_eq!(result, RefusalReport::Decode(author));
    let stopped = report_refusal(Some(Stop::Storage), None, reader, Some(author), |_| {
        panic!("a stop must precede even the visibility probe")
    });
    assert_eq!(stopped, RefusalReport::Stopped(Stop::Storage));
}
