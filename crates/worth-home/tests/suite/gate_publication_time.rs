//! Force time to advance after the gate receives its first sample, without
//! depending on how often authorization or other work reads the clock.
use std::sync::{Arc, Mutex};
use std::time::Duration;

use worth_authz::{Ability, Bypass, GrantTarget};
use worth_home::{Home, Receipt, ReplayActor, ReplayAs};
use worth_id::BranchId;
use worth_relational::{
    BranchPolicyDecl, Error, GateDecl, GateRefusal, InvariantScope, RefMove, MAIN,
};
use worth_store::RamDisk;
use worth_value::Timestamp;

use super::fixture::{clock, open, principal, NODE, SCOPE};
use super::governed::{
    as_principal, fork, govern, grant, item, newest, schema, ALICE, NAME, NO_BAD, OVERRIDE, POLICY,
};

const INITIAL: Timestamp = Timestamp::from_unix_micros(1_000_000);
const PUBLICATION: Timestamp = Timestamp::from_unix_micros(1_000_001);
const LATER: Timestamp = Timestamp::from_unix_micros(1_000_002);
type Decisions = Arc<Mutex<Vec<(RefMove, Timestamp)>>>;

fn timed_home(deadline: Timestamp, seen: &Decisions) -> Home {
    let time = clock();
    let tick = time.clone();
    let decisions = seen.clone();
    let gate = GateDecl::new(
        (NO_BAD, NODE),
        &[NAME],
        |_| Ok(InvariantScope::Table),
        move |landing, _, _, _| {
            // Only Alice's movement advances time. The system undo that
            // prepares a redo must leave the initial sample intact.
            if landing.actor == Some(principal(ALICE)) {
                let mut samples = decisions.lock().unwrap();
                if samples.is_empty() {
                    tick.advance(Duration::from_micros(1)).unwrap();
                }
                samples.push((landing.movement, landing.now));
            }
            if landing.now >= deadline {
                return Err(GateRefusal::default());
            }
            Ok(())
        },
    )
    .bypassable_by(Bypass::By(OVERRIDE));
    let schema = schema(BranchPolicyDecl::new(POLICY).gate(gate), None);
    let home = open(&RamDisk::new(), schema, &time);
    grant(&home, ALICE, &Ability::ALL, GrantTarget::Branch(MAIN));
    grant(&home, ALICE, &Ability::ALL, GrantTarget::Scope(SCOPE));
    home
}

#[derive(Clone, Copy, Debug)]
enum Route {
    Commit,
    Preview,
    FastForward,
    Merge,
    Pick,
    Revert,
    Undo,
    Keep,
    Redo,
}

impl Route {
    fn publish(self, home: &Home, source: BranchId) -> Result<Receipt, Error> {
        let actor = principal(ALICE);
        let replay = |source| {
            ReplayActor::Principal(ReplayAs {
                actor: actor.into(),
                source,
            })
        };
        match self {
            Self::Commit | Self::Preview => {
                let mut tx = home.begin(MAIN, Some(actor.into()))?;
                item(&mut tx, "edit", 1)?;
                if matches!(self, Self::Preview) {
                    home.preview_commit(tx)?.publish().into_result()
                } else {
                    home.commit(tx).into_result()
                }
            }
            Self::FastForward | Self::Merge => {
                home.merge_branch(MAIN, source, &as_principal(ALICE), None)
            }
            Self::Pick => home.cherry_pick(MAIN, home.branch(source)?.head(), replay(source), None),
            Self::Revert => home.revert_commit(MAIN, home.branch(MAIN)?.head(), replay(MAIN), None),
            Self::Undo => home.undo(&home.expected_head(MAIN).unwrap(), Some(actor)),
            Self::Keep => home
                .undo_keeping(&home.expected_head(MAIN).unwrap(), Some(actor.into()))
                .map(|(receipt, _)| receipt),
            Self::Redo => home
                .expected_head(MAIN)
                .and_then(|head| home.redo(&head, &head, Some(actor.into()))),
        }
    }
}

fn assert_rechecked(seen: &Decisions, route: Route, movement: RefMove) {
    let mut samples = seen.lock().unwrap().clone();
    // A disclosed refusal repeats the same decision on visible rows.
    samples.dedup();
    assert_eq!(
        samples,
        [(movement, INITIAL), (movement, PUBLICATION)],
        "{route:?}"
    );
}

#[test]
fn every_movement_rechecks_the_changed_clock_and_lands_only_before_expiry() {
    use Route::*;
    for (route, movement) in [
        (Commit, RefMove::Commit),
        (Preview, RefMove::Commit),
        (FastForward, RefMove::FastForward),
        (Merge, RefMove::Merge),
        (Pick, RefMove::Commit),
        (Revert, RefMove::Revert),
        (Undo, RefMove::Rewind),
        (Keep, RefMove::Rewind),
        (Redo, RefMove::Rewind),
    ] {
        for deadline in [LATER, PUBLICATION] {
            let seen = Decisions::default();
            let home = timed_home(deadline, &seen);
            let source = fork(&home);
            home.act(source, |tx| item(tx, "topic", 1)).unwrap();
            if matches!(route, Merge | Revert | Undo | Keep | Redo) {
                home.act(MAIN, |tx| item(tx, "main", 1)).unwrap();
            }
            // Changing protection clears the redo tip.
            govern(&home, MAIN);
            if matches!(route, Redo) {
                home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
            }
            let head = || home.branch(MAIN).unwrap().head();
            let before = (head(), home.last_lsn());
            let result = route.publish(&home, source);
            assert_rechecked(&seen, route, movement);
            if deadline == PUBLICATION {
                assert!(
                    matches!(result, Err(Error::GateRefused { gate: NO_BAD, .. })),
                    "{route:?}: {result:?}"
                );
                assert_eq!((head(), home.last_lsn()), before, "{route:?}");
            } else {
                let receipt = result.unwrap();
                assert_ne!(head(), before.0, "{route:?}");
                assert_eq!(home.last_lsn().get(), receipt.lsn());
            }
        }
    }
}

#[test]
fn publication_honors_only_the_bypass_recorded_at_seal() {
    for deadline in [INITIAL, PUBLICATION] {
        let seen = Decisions::default();
        let home = timed_home(deadline, &seen);
        let rights = [Ability::Enter, Ability::Commit, Ability::Custom(OVERRIDE)];
        grant(&home, ALICE, &rights, GrantTarget::Branch(MAIN));
        govern(&home, MAIN);
        let before = home.branch(MAIN).unwrap().head();
        let result = Route::Commit.publish(&home, MAIN);
        assert_rechecked(&seen, Route::Commit, RefMove::Commit);
        if deadline == INITIAL {
            result.unwrap();
            assert_eq!(newest(&home, MAIN).bypassed, vec![NO_BAD]);
        } else {
            // The holder had no refusal to waive when the record was sealed.
            assert!(matches!(
                result,
                Err(Error::GateRefused { gate: NO_BAD, .. })
            ));
            assert_eq!(home.branch(MAIN).unwrap().head(), before);
        }
    }
}
