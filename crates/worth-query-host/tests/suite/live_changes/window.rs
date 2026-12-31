use super::*;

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
            let on = editor.branch().unwrap();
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
