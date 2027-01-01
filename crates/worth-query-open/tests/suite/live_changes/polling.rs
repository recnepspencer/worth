use super::*;
use worth_query_ops::OpsSessionExt;

#[test]
fn a_change_survives_a_poll_refused_at_any_step_and_is_told_once() {
    let wide = 1 << 20;
    let cases = [
        Owing {
            named: "commits owe a delta",
            capacity: 8,
            window: wide,
            commits: 2,
            after_drain: 2,
            told: |frame| matches!(frame, Frame::Delta(rows) if rows.len() == 2),
        },
        Owing {
            named: "a lag owes a reset",
            capacity: 1,
            window: wide,
            commits: 3,
            after_drain: 1,
            told: |frame| *frame == Frame::Reset(2),
        },
        Owing {
            named: "commits past the byte window owe a reset",
            capacity: 8,
            window: 1,
            commits: 2,
            after_drain: 3,
            told: |frame| *frame == Frame::Reset(2),
        },
    ];
    for owing in &cases {
        let runs: Vec<_> = (1..).map(|nth| told_past(owing, nth)).take(16).collect();
        let steps = runs.iter().take_while(|(ended, _)| ended.is_some()).count();
        let clean = &runs[steps].1;
        assert!((owing.told)(&clean[0]), "{}: {:?}", owing.named, clean[0]);
        assert_eq!(clean[1], Frame::Quiet, "{}", owing.named);
        for (step, (ended, told)) in runs[..steps].iter().enumerate() {
            if *ended == Some(Err(())) {
                assert_eq!(told, clean, "{}, refused at step {step}", owing.named);
            }
        }
        // The subscription samples the clock as it is drained. Refused there
        // it owes a lag of its own, so the poll answers instead of failing.
        let drained = runs.iter().position(|(ended, _)| *ended == Some(Ok(())));
        let drained = drained.expect("the drain samples the clock");
        assert_eq!(steps - drained - 1, owing.after_drain, "{}", owing.named);
        assert_eq!(runs[drained].1[1], Frame::Quiet, "{}", owing.named);
    }
}

#[test]
fn a_stream_repays_what_refused_polls_drained_as_the_delivery_model_proves() {
    use super::super::lean_vectors::{definition, numbers};
    let model = include_str!("../../../../../proofs/lean/live_footprint/LiveFootprint.lean");
    let list = |name: &str| numbers(definition(model, name));
    let retained = usize::try_from(list("retained")[0]).unwrap();
    let clock = RefusedReads::new();
    let (home, editor) = editor_under(&clock, 1 << 20, retained);
    // Two branches one authority decides, each with a row the other lacks.
    let feature = editor.branches().create("feature").unwrap();
    let elsewhere = home.session(editor.principal()).unwrap();
    elsewhere.branches().switch(feature).unwrap();
    insert(&elsewhere, "feature only");
    insert(&editor, "main only");
    let mut stream = editor.changes().unwrap();
    let (mut landed, mut told) = (0, Vec::new());
    for step in list("streamScript").chunks(3) {
        for _ in 0..step[0] {
            landed += 1;
            insert(&editor, &format!("landed{landed}"));
        }
        if step[1] == 1 {
            let on = editor.current_branch().unwrap();
            let other = if on == MAIN { feature } else { MAIN };
            editor.branches().switch(other).unwrap();
        }
        let frame = match step[2] {
            0 => stream.poll(),
            at => {
                let nth = if at == 1 { ENTERING } else { READING } + step[1] * FOLLOWING;
                let (refused, reached) = clock.refusing(nth, || stream.poll());
                assert!(reached && refused.is_err(), "{step:?}: {refused:?}");
                refused
            }
        };
        match frame {
            Ok(Frame::Quiet) => told.push(0),
            Ok(Frame::Delta(_)) => told.push(1),
            Ok(Frame::Reset(missed)) => told.extend([2, missed]),
            Err(_) => told.push(3),
            Ok(Frame::Pending { .. }) => panic!("a change stream has no pace"),
        }
    }
    assert_eq!(told, list("streamVector"));
}
