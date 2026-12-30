//! A real losing attempt and a successful retry. Preparation here means
//! the end of the action's writes. Home::commit seals and fences together.
use super::super::fixture::unbounded_work;
use super::super::fixture::{admit, principal, SCOPE};
use super::super::group_summary::{insert, setup, total, PRICE, SUM};
use super::{int, itf, same_as_committed, string};
use worth_authz::Ability;
use worth_home::CommitOutcome;
use worth_relational::{ConflictReason, Error, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

#[test]
fn group_draft_replays_the_prefix_seen_before_losing_and_retrying() {
    let (home, owner) = setup(&RamDisk::new());
    let left = principal(2);
    let right = principal(3);
    for who in [left, right] {
        admit(&home, who, SCOPE, &[Ability::Read, Ability::Write]);
    }
    let hold = home
        .act(MAIN, |tx| {
            insert(tx, owner, 7, 100)?;
            insert(tx, owner, 7, 0)
        })
        .unwrap()
        .0;
    let mut states = Vec::new();
    let (mut pending, mut rival) = (None, None);
    let mut phase = "idle";
    for op in [
        "start",
        "begin",
        "read7",
        "rightRead",
        "stage",
        "read7",
        "prepare",
        "credit",
        "publish",
        "retry",
        "stage",
        "read7",
        "prepare",
        "publish",
    ] {
        let mut answer = (0, 0);
        match op {
            "start" => {}
            "begin" | "retry" => {
                pending = Some(home.begin(MAIN, Some(left.into())).unwrap());
                phase = "open";
            }
            "read7" => {
                answer = pending
                    .as_mut()
                    .unwrap()
                    .group_total(SUM, owner, &[Value::Int(7)])
                    .unwrap()
            }
            "rightRead" => {
                let mut tx = home.begin(MAIN, Some(right.into())).unwrap();
                answer = tx.group_total(SUM, owner, &[Value::Int(7)]).unwrap();
                rival = Some(tx);
            }
            "stage" => pending
                .as_mut()
                .unwrap()
                .put(hold, PRICE, vec![Value::Int(-60)])
                .unwrap(),
            "credit" => {
                let mut tx = rival.take().unwrap();
                insert(&mut tx, owner, 7, 60).unwrap();
                assert!(home.commit(tx).is_committed());
            }
            "prepare" => {
                pending
                    .as_mut()
                    .unwrap()
                    .stage(&unbounded_work(), |_| Ok(()))
                    .unwrap();
                phase = "prepared";
            }
            "publish" => {
                phase = match home.commit(pending.take().unwrap()) {
                    CommitOutcome::Committed(_) => "done",
                    CommitOutcome::ProvenNoEffect(Error::Conflict(
                        ConflictReason::ReadSetChanged,
                    )) => "lost",
                    other => panic!("unexpected publication {other:?}"),
                }
            }
            _ => panic!("unknown operation"),
        }
        let [(c7, s7), (c8, s8)] = [7, 8].map(|k| total(&home, owner, k));
        states.push(vec![
            ("op", string(op)),
            ("phase", string(phase)),
            ("count", int(answer.0.try_into().unwrap())),
            ("sum", int(answer.1.try_into().unwrap())),
            ("count7", int(c7.try_into().unwrap())),
            ("sum7", int(s7.try_into().unwrap())),
            ("count8", int(c8.try_into().unwrap())),
            ("sum8", int(s8.try_into().unwrap())),
        ]);
    }
    assert_eq!(phase, "done");
    assert_eq!(total(&home, owner, 7), (3, 100));
    same_as_committed(
        "conformance/group_draft.itf.json",
        include_str!("../../../../../proofs/quint/conformance/group_draft.itf.json"),
        &itf(&states),
    );
}
