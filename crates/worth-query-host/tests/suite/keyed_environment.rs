//! Only the original, still visible creation answers a lost reply.
use std::sync::Barrier;
use std::time::Duration;

use worth_query_host::{
    Ability, Acted, EffectPosture, Error, Grant, GrantTarget, IdempotencyUnknownReason, PurposeId,
    RamDisk, RamMedia, Rights, RunKey, Stamp, MAIN,
};

use super::branch_lifecycle_rights::insert;
use super::fixture::{clock, config, config_at, open_on, principal, ram_home, OWNER};

const KEY: RunKey = RunKey::unbounded([17; 32]);
const OTHER: RunKey = RunKey::unbounded([18; 32]);

#[test]
fn lost_reply_recovers_the_original_cut_and_stamp_after_a_move_and_restart() {
    for checkpoint in [false, true] {
        let disk = RamDisk::new();
        let reopen = || open_on(RamMedia::new(&disk), config());
        let (actor, expected, id, published) = {
            let home = reopen();
            let actor = principal(&home, "planner", OWNER);
            let session = home.session(actor).unwrap();
            insert(&session, "original").unwrap();
            let expected = session.expected_head().unwrap();
            let before = home.media_counters();
            let (id, published) = session
                .branches()
                .fork_environment_keyed("release/test", KEY, expected)
                .and_then(Acted::executed)
                .unwrap();
            assert_eq!(home.media_counters().since(&before).syncs(), 1);
            assert_ne!(published.stamp(), Stamp::ZERO);
            assert_eq!(published.branch(), MAIN);
            assert!(published.effects().is_empty());
            if checkpoint {
                home.checkpoint().unwrap();
            }
            (actor, expected, id, published)
        };
        disk.crash();
        let home = reopen();
        let session = home.session(actor).unwrap();
        let branches = session.branches();
        insert(&session, "later").unwrap();
        let moved = session.expected_head().unwrap();
        assert_ne!(expected.head(), moved.head());
        let before = home.media_counters();
        assert!(matches!(
            branches.fork_environment_keyed("release/test", KEY, expected),
            Ok(Acted::Replayed { stamp, effects, .. }) if stamp == published.stamp() && effects.is_empty()
        ));
        assert_eq!(branches.created_environment(KEY).unwrap(), id);
        assert_eq!(branches.lookup("release/test").unwrap(), id);
        assert!(branches.protection(id).unwrap().forbids_direct_writes());
        assert_eq!(home.media_counters().since(&before).write_bytes, 0);
        assert!(matches!(
            branches.fork_environment_keyed("release/test", KEY, moved),
            Ok(Acted::Conflict)
        ));
        branches.switch(id).unwrap();
        assert_eq!(session.expected_head().unwrap().head(), expected.head());
        assert_eq!(branches.effect_posture().unwrap(), EffectPosture::Inert);
    }
}

#[test]
fn a_stale_first_cut_leaves_both_the_key_and_the_name_free_even_after_aba() {
    let home = ram_home();
    let session = home.session(principal(&home, "planner", OWNER)).unwrap();
    insert(&session, "plan").unwrap();
    let stale = session.expected_head().unwrap();
    session.history().undo().unwrap();
    session.history().redo().unwrap();
    let current = session.expected_head().unwrap();
    assert_eq!(stale.head(), current.head());
    assert_ne!(stale.movement_generation(), current.movement_generation());
    let branches = session.branches();
    assert!(matches!(
        branches.fork_environment_keyed("trial", KEY, stale),
        Err(Error::HeadMoved { branch: MAIN })
    ));
    assert!(branches.list("").unwrap().is_empty());
    assert!(matches!(
        branches.created_environment(KEY),
        Err(Error::CreationNoLongerVisible)
    ));
    let (id, _) = branches
        .fork_environment_keyed("trial", KEY, current)
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(branches.created_environment(KEY).unwrap(), id);
    assert!(matches!(
        branches.fork_environment_keyed("trial", KEY, stale),
        Ok(Acted::Conflict)
    ));
}

#[test]
fn a_key_cannot_change_name_actor_purpose_or_source_even_at_the_same_head() {
    let home = ram_home();
    let actor = principal(&home, "planner", OWNER);
    let other = principal(&home, "other", OWNER);
    let session = home.session(actor).unwrap();
    let expected = session.expected_head().unwrap();
    let branches = session.branches();
    let source = branches.create("source").unwrap();
    let (id, _) = branches
        .fork_environment_keyed("preview", KEY, expected)
        .and_then(Acted::executed)
        .unwrap();
    assert!(matches!(
        branches.fork_environment_keyed("different", KEY, expected),
        Ok(Acted::Conflict)
    ));
    for changed in [
        home.session(other).unwrap(),
        home.session(actor)
            .unwrap()
            .with_purpose(Some(PurposeId::new(1))),
    ] {
        assert_eq!(changed.branches().lookup("preview").unwrap(), id);
        assert!(matches!(
            changed
                .branches()
                .fork_environment_keyed("preview", KEY, expected),
            Ok(Acted::Conflict)
        ));
        assert!(matches!(
            changed.branches().created_environment(KEY),
            Err(Error::CreationNoLongerVisible)
        ));
    }
    branches.switch(source).unwrap();
    let sibling = session.expected_head().unwrap();
    assert_eq!(expected.head(), sibling.head());
    for token in [expected, sibling] {
        assert!(matches!(
            branches.fork_environment_keyed("preview", KEY, token),
            Ok(Acted::Conflict)
        ));
    }
    assert!(matches!(
        branches.created_environment(KEY),
        Err(Error::CreationNoLongerVisible)
    ));
    let (nested, _) = branches
        .fork_environment_keyed("nested", OTHER, sibling)
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(branches.created_environment(OTHER).unwrap(), nested);
    branches.switch(MAIN).unwrap();
    assert_eq!(branches.created_environment(KEY).unwrap(), id);
    assert!(matches!(
        branches.fork_environment_keyed("preview", KEY, sibling),
        Ok(Acted::Conflict)
    ));
    assert_eq!(branches.list("").unwrap().len(), 3);
}

#[test]
fn racing_creations_publish_one_branch_and_only_the_winning_receipt() {
    for second in [KEY, OTHER] {
        let home = ram_home();
        let actor = principal(&home, "planner", OWNER);
        let session = home.session(actor).unwrap();
        let branches = session.branches();
        let expected = session.expected_head().unwrap();
        let start = Barrier::new(2);
        let attempt = |key| {
            let caller = home.session(actor).unwrap();
            start.wait();
            caller
                .branches()
                .fork_environment_keyed("preview", key, expected)
        };
        let (a, b) = std::thread::scope(|scope| {
            let a = scope.spawn(|| attempt(KEY));
            let b = attempt(second);
            (a.join().unwrap(), b)
        });
        let (id, receipt, loser, result) = match (a, b) {
            (Ok(Acted::Executed(id, receipt)), result) => (id, receipt, second, result),
            (result, Ok(Acted::Executed(id, receipt))) => (id, receipt, KEY, result),
            pair => panic!("no winner: {pair:?}"),
        };
        assert_eq!(branches.list("").unwrap(), vec![("preview".into(), id)]);
        if second == KEY {
            assert!(
                matches!(result, Ok(Acted::Replayed { stamp, .. }) if stamp == receipt.stamp())
            );
            assert_eq!(branches.created_environment(KEY).unwrap(), id);
        } else {
            assert!(matches!(result, Err(Error::BranchName { exists: true })));
            let winner = if loser == KEY { OTHER } else { KEY };
            assert_eq!(branches.created_environment(winner).unwrap(), id);
            assert!(matches!(
                branches.created_environment(loser),
                Err(Error::CreationNoLongerVisible)
            ));
            let (next, _) = branches
                .fork_environment_keyed("free", loser, expected)
                .and_then(Acted::executed)
                .unwrap();
            assert_eq!(next.get(), id.get() + 1);
        }
    }
}

#[test]
fn deletion_name_reuse_and_revocation_have_the_same_replay_observations() {
    let mut observations = Vec::new();
    for world in [
        "deleted",
        "reused",
        "source entry",
        "source fork",
        "target entry",
    ] {
        let home = ram_home();
        let actor = principal(&home, "planner", OWNER);
        let session = home.session(actor).unwrap();
        let branches = session.branches();
        let expected = session.expected_head().unwrap();
        let (id, _) = branches
            .fork_environment_keyed("trial", KEY, expected)
            .and_then(Acted::executed)
            .unwrap();
        assert_eq!(branches.created_environment(KEY).unwrap(), id);
        if world == "deleted" || world == "reused" {
            branches.delete("trial").unwrap();
            if world == "reused" {
                let (new, _) = branches
                    .fork_environment_keyed("trial", OTHER, expected)
                    .and_then(Acted::executed)
                    .unwrap();
                assert_ne!(new, id);
                assert_eq!(branches.created_environment(OTHER).unwrap(), new);
            }
        } else {
            let (target, ability) = match world {
                "source entry" => (MAIN, Ability::Enter),
                "source fork" => (MAIN, Ability::Fork),
                _ => (id, Ability::Enter),
            };
            let g = home.governance();
            g.grant(&Grant::deny(
                g.grant_id(b"withdraw"),
                actor,
                Rights::of(&[ability]),
                GrantTarget::Branch(target),
            ))
            .unwrap();
            if target == MAIN {
                assert_eq!(branches.lookup("trial").unwrap(), id);
            } else {
                assert!(branches.lookup("trial").is_err());
            }
        }
        let before = home.media_counters();
        for refusal in [
            branches.created_environment(KEY).unwrap_err(),
            branches
                .fork_environment_keyed("trial", KEY, expected)
                .unwrap_err(),
        ] {
            assert!(
                matches!(refusal, Error::CreationNoLongerVisible),
                "{world}: {refusal:?}"
            );
            assert!(refusal.spec().s8_oracle_safe);
            observations.push((refusal.spec(), refusal.to_string(), format!("{refusal:?}")));
        }
        assert_eq!(home.media_counters().since(&before).write_bytes, 0);
    }
    assert!(observations.iter().all(|obs| obs == &observations[0]));
}

#[test]
fn a_retired_key_never_recreates_a_deleted_environment() {
    let time = clock();
    let home = open_on(RamMedia::new(&RamDisk::new()), config_at(time.clone()));
    let session = home.session(principal(&home, "planner", OWNER)).unwrap();
    let branches = session.branches();
    let expected = session.expected_head().unwrap();
    let window = RunKey::windowed(home.clock().unwrap(), [19; 32]);
    let create = |name, key| branches.fork_environment_keyed(name, key, expected);
    create("short", window).and_then(Acted::executed).unwrap();
    let (kept, _) = create("long", KEY).and_then(Acted::executed).unwrap();
    branches.delete("short").unwrap();
    time.advance(Duration::from_secs(1)).unwrap();
    assert_eq!(home.storage().retire_keyed_runs(Duration::ZERO).unwrap(), 1);
    for refusal in [
        branches.created_environment(window).unwrap_err(),
        create("short", window).unwrap_err(),
    ] {
        assert!(matches!(
            refusal,
            Error::IdempotencyUnknown {
                reason: IdempotencyUnknownReason::RetentionExpired
            }
        ));
    }
    assert_eq!(branches.list("").unwrap(), vec![("long".into(), kept)]);
    assert_eq!(branches.created_environment(KEY).unwrap(), kept);
}

#[test]
fn losing_the_sync_reply_recovers_both_name_and_receipt_or_neither() {
    use worth_store::{FaultEffect, FaultPlan, MediaOp};
    for fault in [FaultEffect::CrashBefore, FaultEffect::CrashAfter] {
        let disk = RamDisk::new();
        let reopen = || open_on(RamMedia::new(&disk), config());
        let who = principal(&reopen(), "planner", OWNER);
        let opening = reopen().media_counters().file_syncs();
        let expected = {
            let plan = FaultPlan::crash_at(MediaOp::Sync, opening + 1, fault);
            let home = open_on(RamMedia::with_faults(&disk, plan), config());
            let session = home.session(who).unwrap();
            let cut = session.expected_head().unwrap();
            let reply = session.branches().fork_environment_keyed("trial", KEY, cut);
            assert!(matches!(reply, Ok(Acted::Indeterminate(_))), "{reply:?}");
            cut
        };
        assert_eq!(disk.crashes(), 1);
        let home = reopen();
        let session = home.session(who).unwrap();
        let branches = session.branches();
        let recovered = branches.created_environment(KEY);
        let retry = branches
            .fork_environment_keyed("trial", KEY, expected)
            .unwrap();
        let id = if fault == FaultEffect::CrashAfter {
            assert!(matches!(retry, Acted::Replayed { .. }));
            recovered.unwrap()
        } else {
            assert!(matches!(recovered, Err(Error::CreationNoLongerVisible)));
            retry.executed().unwrap().0
        };
        assert_eq!(branches.list("").unwrap(), vec![("trial".into(), id)]);
        assert_eq!(branches.created_environment(KEY).unwrap(), id);
    }
}

#[test]
fn distinct_names_on_different_source_lanes_still_compete_for_one_key() {
    let home = ram_home();
    let who = principal(&home, "planner", OWNER);
    let first = home.session(who).unwrap();
    let second = home.session(who).unwrap();
    let source = first.branches().create("source").unwrap();
    second.branches().switch(source).unwrap();
    let start = Barrier::new(2);
    let attempt = |session: &worth_query_host::Session<super::fixture::Cad>, name| {
        let expected = session.expected_head().unwrap();
        start.wait();
        session
            .branches()
            .fork_environment_keyed(name, KEY, expected)
            .unwrap()
    };
    let (a, b) = std::thread::scope(|scope| {
        let a = scope.spawn(|| attempt(&first, "trial/a"));
        let b = attempt(&second, "trial/b");
        (a.join().unwrap(), b)
    });
    let (winner, name, id) = match (a, b) {
        (Acted::Executed(id, _), Acted::Conflict) => (&first, "trial/a", id),
        (Acted::Conflict, Acted::Executed(id, _)) => (&second, "trial/b", id),
        answers => panic!("one Home key must have one winner: {answers:?}"),
    };
    assert_eq!(winner.branches().created_environment(KEY).unwrap(), id);
    assert_eq!(
        first.branches().list("trial/").unwrap(),
        vec![(name.into(), id)]
    );
}
