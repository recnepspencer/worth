//! The witness release rule of `proofs/lean/composition/witnessed_settlement`,
//! replayed on a real home: an answer is in hand, computed or reused, while
//! the head becomes each one Lean decided. What a producer computed is let go
//! under the exact posture it was computed in, so there a posture that moved
//! refuses too. The pin, asked again, also judges each witness where the pin
//! has it, so there a partition revoked under one hides the row too.

use super::reports::reporting;
use super::*;
use crate::suite::lean_vectors::{definition, numbers};
use crate::suite::one_job::AskOnce;

const RELEASE: &str =
    include_str!("../../../../../proofs/lean/composition/witnessed_settlement/WitnessRelease.lean");

/// Lean's partition `n`: 1 to 3 are the owners', 4 granted too, 5 never.
fn partition(n: u64) -> ScopeKey {
    scope(30 + n)
}

/// Makes the head `placed`, with the row retracted unless it `stands`.
fn become_head(world: &World, placed: &[u64], stands: u64, revoked: u64) {
    let mut ops = Vec::new();
    if stands == 0 {
        ops.push(part_from_op(world.parts[0]));
    }
    for (part, (at, &to)) in world.parts.into_iter().zip((1..).zip(placed)) {
        match to {
            0 => ops.push(YardOp::DeletePart { part }),
            to if to != at => ops.push(YardOp::MoveScope {
                part,
                scope: partition(to).get(),
            }),
            _ => {}
        }
    }
    edit_ops(&world.author, ops);
    if revoked != 0 {
        let scope = partition(revoked);
        let label = format!("reader in {}", scope.get());
        let id = worth_query_host::grant_named(label.as_bytes());
        world
            .home
            .govern(|tx| tx.revoke(GrantTarget::Scope(scope), id))
            .unwrap();
    }
}

fn replayed(reuse: bool) {
    let granted: Vec<_> = (numbers(definition(RELEASE, "grantedScopes")).into_iter())
        .map(partition)
        .collect();
    let heads = numbers(definition(RELEASE, "headVector"));
    let verdicts = numbers(definition(RELEASE, "verdictVector"));
    assert_eq!(heads.len() / 5, verdicts.len() / 2);
    for (case, verdict) in heads.chunks(5).zip(verdicts.chunks(2)) {
        let (world, reports) = reporting(&RamDisk::new(), &granted);
        let (pin, before) = (world.pin(), world.posture());
        if reuse {
            assert_eq!(pin.once::<Report>(world.band(0)).unwrap(), 1);
            assert_eq!(reports.take(), [0]);
        }
        let asked = world.band(u32::from(reuse));
        let answer = (reports.hold).during(
            || pin.once::<Report>(asked),
            || become_head(&world, &case[..3], case[3], case[4]),
        );
        assert_eq!(reports.take(), [u32::from(reuse)], "its child was reused");
        assert_eq!(world.posture() == before, verdict[0] == 1, "{case:?}");
        let pinned_stands = !(1..=3).contains(&case[4]);
        let shown = verdict[1] == 1 && pinned_stands;
        assert_eq!(
            world.clashes(&pin).len() == 1,
            shown,
            "{case:?} asked again"
        );
        match answer {
            Ok(1) => assert_eq!(verdict, [1, 1], "{case:?} was released"),
            Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE" => {
                assert_ne!(verdict, [1, 1], "{case:?} was refused")
            }
            other => panic!("{case:?}: {other:?}"),
        }
    }
}

#[test]
fn an_answer_in_hand_is_released_exactly_where_lean_releases_it() {
    replayed(false);
}

#[test]
fn a_reused_answer_is_released_exactly_where_lean_releases_it() {
    replayed(true);
}
