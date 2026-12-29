//! Observe two references, let a peer move either, then present the saved fences.
use super::{
    home, int, itf, labelled, same_as_committed, string, DurabilityPolicy, Error, ForkNote, MAIN,
};

#[test]
fn stale_history_fences_match_the_quint_trace() {
    let home = home();
    labelled(&home, "base", 1);
    let source = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    labelled(&home, "next", 2);
    let tip = home.expected_head(MAIN).unwrap();
    home.undo(&tip, None).unwrap();
    let heads = || {
        (
            home.expected_head(source).unwrap(),
            home.expected_head(MAIN).unwrap(),
        )
    };
    let (start, base) = heads();
    let (mut from, mut to) = heads();
    let mut states = Vec::new();
    for op in [
        "open", "redo", "observe", "undo", "observe", "peer", "peer", "redo", "observe", "source",
        "redo", "source", "redo", "observe", "redo", "observe", "peer", "peer", "undo",
    ] {
        let reply = match op {
            "open" => "open",
            "observe" => {
                (from, to) = heads();
                "seen"
            }
            "source" => {
                let head = heads().0;
                if head == start {
                    home.act(source, |tx| Ok(super::label(tx, "other", 3)))
                        .unwrap();
                } else {
                    home.undo(&head, None).unwrap();
                }
                "source"
            }
            "peer" => {
                let head = heads().1;
                if head.head() == tip.head() {
                    home.undo(&head, None).unwrap();
                } else {
                    home.redo(&head, &head, None).unwrap();
                }
                "peer"
            }
            "redo" | "undo" => {
                let result = if op == "undo" {
                    home.undo_keeping(&to, None).map(|r| r.0)
                } else {
                    home.redo(&from, &to, None)
                };
                match result {
                    Ok(receipt) => {
                        assert_eq!(receipt.head(), Some(heads().1));
                        "moved"
                    }
                    Err(Error::HeadMoved { .. }) => "stale",
                    other => panic!("{other:?}"),
                }
            }
            _ => unreachable!(),
        };
        let (src, dst) = heads();
        assert!([base.head(), tip.head()].contains(&dst.head()));
        states.push(vec![
            ("op", string(op)),
            ("src", int(i64::from(src.head() != start.head()))),
            (
                "srcGen",
                int((src.movement_generation() - start.movement_generation())
                    .try_into()
                    .unwrap()),
            ),
            ("dst", int(i64::from(dst.head() == tip.head()))),
            (
                "dstGen",
                int((dst.movement_generation() - base.movement_generation())
                    .try_into()
                    .unwrap()),
            ),
            ("reply", string(reply)),
        ]);
    }
    same_as_committed(
        "relational/history_heads.itf.json",
        include_str!("../../../../../proofs/quint/relational/history_heads.itf.json"),
        &itf(&states),
    );
}
