use super::super::fixture::SCOPE;
use super::super::live_footprints::{insert, set, world, Account, World};
use super::{op, same_as_committed, Answer, Trace};
use worth_query_host::{grant_named, Error, GrantTarget, Live, SnapshotRead};

const TRACE: &str = include_str!("../../../../../proofs/quint/host/recorded.itf.json");

fn outcome(frame: Live<i64>) -> Answer {
    match frame {
        Live::Value(value) => ("value", value, 0),
        Live::Refused(_) => ("refused", 0, 0),
        Live::Pending(_) => ("pending", 0, 0),
        Live::Withdrawn => ("withdrawn", 0, 0),
    }
}

#[test]
fn refusal_settles_and_recovery_needs_no_new_subscription() {
    let World {
        home,
        editor,
        viewer,
        ..
    } = world();
    let row = insert(&editor, "answer", 1);
    let mut watch = viewer
        .watch(
            move |r, _| {
                let rank = r
                    .field(row, Account::RANK)?
                    .present()
                    .ok_or(Error::not_found_entity(row.id()))?;
                if rank == 0 {
                    return Err(Error::invariant_violation("rank", "zero"));
                }
                Ok(rank % 2)
            },
            || {},
        )
        .unwrap();
    let mut trace = Trace::new();
    let mut tell = |event, arg, answer| trace.push(op(event, 0, (arg, 0, 0)), answer);
    for (step, (rank, expected)) in [
        (1, "value"),
        (3, "pending"),
        (0, "refused"),
        (1, "value"),
        (2, "withdrawn"),
    ]
    .into_iter()
    .enumerate()
    {
        if step > 0 {
            set(&editor, row, Account::RANK, rank);
            tell("write", rank, ("ok", 0, 0));
        }
        let offered = watch.frames().unwrap();
        tell("evaluate", 0, ("ok", 0, 0));
        if expected == "withdrawn" {
            home.govern(|tx| tx.revoke(GrantTarget::Scope(SCOPE), grant_named(b"viewer")))
                .unwrap();
            tell("revoke", 0, ("ok", 0, 0));
        }
        let result = outcome(offered.accept().unwrap());
        assert_eq!(result.0, expected);
        tell("release", 0, result);
    }
    same_as_committed("recorded.itf.json", TRACE, &trace.render());
}

#[test]
fn recorded_watch_hidden_commit_during_a_target_switch_preserves_the_delivered_value() {
    use super::super::scope_twins::switch_during_watch;
    const RETRIES: &str = include_str!("../../../../../proofs/quint/host/watch_retry.itf.json");
    let mut trace = Trace::new();
    let still = switch_during_watch(1, false);
    let hidden = switch_during_watch(1, true);
    assert_eq!(still, (Live::Value(Some(0)), 0));
    assert_eq!(hidden, still);
    let (Live::Value(Some(left)), Live::Value(Some(right))) = (still.0, hidden.0) else {
        panic!("both watches must deliver a disclosed value");
    };
    trace.push(op("flip", 0, (0, 0, 0)), ("ok", 0, 0));
    trace.push(op("finish", 0, (0, 0, 0)), ("value", left, right));
    same_as_committed("watch_retry.itf.json", RETRIES, &trace.render());
}

#[test]
fn recorded_watch_yields_after_two_disclosed_supersessions() {
    // The first publication precedes registration. The next two flip a
    // selector already covered by the installed union.
    let (answer, wakes) = super::super::scope_twins::switch_during_watch(3, false);
    assert!(matches!(answer, Live::Pending(Some(_))));
    assert_eq!(wakes, 2);
}
