//! The witness release rule of `proofs/lean/composition/witnessed_settlement`,
//! replayed on a real home: an answer is in hand, computed or reused, while
//! the head becomes each one Lean decided. What a producer computed is let go
//! under the exact posture it was computed in, so there a posture that moved
//! refuses too. The pin, asked again, also judges each witness where the pin
//! has it, so there a partition revoked under one hides the row too.

use super::memos::{all, count, counted};
use super::*;
use crate::suite::fixture::{observed, Memo};
use crate::suite::lean_vectors::{definition, numbers};
use crate::suite::one_job::DemandOnce;

const RELEASE: &str =
    include_str!("../../../../../proofs/lean/composition/witnessed_settlement/WitnessRelease.lean");

/// Lean's partition `n`: 1 to 3 are the owners', 4 granted too, 5 never.
fn partition(n: u64) -> ScopeKey {
    scope(30 + n)
}

/// Makes the head `placed`, with the row retracted unless it `stands`.
fn become_head(world: &World, placed: &[u64], stands: u64, revoked: u64) {
    edit(&world.author, |d| {
        if stands == 0 {
            part_from(d, world.parts[0])?;
        }
        for (part, (at, &to)) in world.parts.into_iter().zip((1..).zip(placed)) {
            match to {
                0 => d.delete(part)?,
                to if to != at => d.move_scope(part, partition(to))?,
                _ => {}
            }
        }
        Ok(())
    });
    if revoked != 0 {
        let scope = partition(revoked);
        let label = format!("reader in {}", scope.get());
        let governance = world.home.governance();
        let id = governance.grant_id(label.as_bytes());
        governance.revoke(GrantTarget::Scope(scope), id).unwrap();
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
        let world = world(false, &granted);
        let (pin, before) = (world.pin(), world.posture());
        if reuse {
            assert_eq!(counted(&world, &pin), (1, Memo::Produced));
        }
        let (answer, memo) = observed(&world.home, || {
            pin.ask_once::<Report>(all(), |reads, work| {
                let seen = match reuse {
                    true => reads.produce::<ClashCount>(all(), count(world.parts))?,
                    false => count(world.parts)(reads, work)?,
                };
                assert_eq!(seen, 1);
                become_head(&world, &case[..3], case[3], case[4]);
                Ok(seen)
            })
        });
        assert_eq!(memo == Memo::Reused, reuse);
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
            Err(Error::ReleaseUnavailable) => assert_ne!(verdict, [1, 1], "{case:?} was refused"),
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
