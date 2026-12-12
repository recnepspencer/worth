use super::*;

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
fn a_new_creation_cannot_change_an_expired_lookup_or_retry() {
    for reuse in [false, true] {
        let time = clock();
        let home = open_on(RamMedia::new(&RamDisk::new()), config_at(time.clone()));
        let session = home.session(principal(&home, "alice", OWNER)).unwrap();
        let branches = session.branches();
        let expected = session.expected_head().unwrap();
        let window = || RunKey::windowed(home.clock().unwrap(), [21; 32]);
        let old = window();
        let create = |name, key| branches.fork_environment_keyed(name, key, expected);
        create("early", old).and_then(Acted::executed).unwrap();
        time.advance(Duration::from_secs(1)).unwrap();
        assert_eq!(home.storage().retire_keyed_runs(Duration::ZERO).unwrap(), 1);
        if reuse {
            let (id, _) = create("late", window()).and_then(Acted::executed).unwrap();
            assert_eq!(branches.created_environment(window()).unwrap(), id);
        }
        let lookup = branches.created_environment(old);
        let retry = create("early", old);
        assert!(
            matches!(
                lookup,
                Err(Error::IdempotencyUnknown {
                    reason: IdempotencyUnknownReason::RetentionExpired
                })
            ) && matches!(
                retry,
                Err(Error::IdempotencyUnknown {
                    reason: IdempotencyUnknownReason::RetentionExpired
                })
            ),
            "reuse={reuse}: {lookup:?}, {retry:?}"
        );
    }
}

#[test]
fn a_hidden_creation_cannot_be_probed_or_block_another_principals_fork() {
    for shared in [false, true] {
        for occupied in [false, true] {
            let home = ram_home();
            let alice = home.session(principal(&home, "alice", OWNER)).unwrap();
            let bob = home.session(principal(&home, "bob", OWNER)).unwrap();
            let g = home.governance();
            let hide = |label, who, branch| {
                g.grant(&Grant::deny(
                    g.grant_id(label),
                    who,
                    Rights::of(&[Ability::Enter, Ability::Fork]),
                    GrantTarget::Branch(branch),
                ))
                .unwrap();
            };
            if !shared {
                let a = alice.branches().create("alice-space").unwrap();
                let b = bob.branches().create("bob-space").unwrap();
                alice.branches().switch(a).unwrap();
                bob.branches().switch(b).unwrap();
                hide(b"alice", bob.principal(), a);
                hide(b"bob", alice.principal(), b);
            }
            let stale = bob.expected_head().unwrap();
            insert(&bob, "advance").unwrap();
            let current = bob.expected_head().unwrap();
            if occupied {
                let (secret, _) = alice
                    .branches()
                    .fork_environment_keyed("alice/private", KEY, alice.expected_head().unwrap())
                    .and_then(Acted::executed)
                    .unwrap();
                hide(b"secret", bob.principal(), secret);
                assert!(bob.branches().lookup("alice/private").is_err());
            }
            let branches = bob.branches();
            assert!(matches!(
                branches.created_environment(KEY),
                Err(Error::CreationNoLongerVisible)
            ));
            let probe = branches.fork_environment_keyed("bob/trial", KEY, stale);
            let fork = branches.fork_environment_keyed("bob/trial", KEY, current);
            assert!(
                matches!(probe, Err(Error::HeadMoved { .. }))
                    && matches!(fork, Ok(Acted::Executed(..))),
                "shared={shared} occupied={occupied}: {probe:?}, {fork:?}"
            );
            let (id, _) = fork.and_then(Acted::executed).unwrap();
            assert_eq!(branches.created_environment(KEY).unwrap(), id);
            if occupied {
                assert_ne!(alice.branches().created_environment(KEY).unwrap(), id);
            }
        }
    }
}

#[test]
fn another_principals_hidden_creation_never_changes_an_expired_answer() {
    let mut observations = Vec::new();
    for created in [false, true] {
        for occupied in [false, true] {
            let time = clock();
            let home = open_on(RamMedia::new(&RamDisk::new()), config_at(time.clone()));
            let alice = home.session(principal(&home, "alice", OWNER)).unwrap();
            let bob = home.session(principal(&home, "bob", OWNER)).unwrap();
            let expected = bob.expected_head().unwrap();
            let window = || RunKey::windowed(home.clock().unwrap(), [23; 32]);
            let old = window();
            let create = |who: &worth_query_host::Session<_>, name, key| {
                who.branches()
                    .fork_environment_keyed(name, key, expected)
                    .and_then(Acted::executed)
            };
            if created {
                create(&bob, "bob/early", old).unwrap();
            }
            time.advance(Duration::from_secs(1)).unwrap();
            let retired = home.storage().retire_keyed_runs(Duration::ZERO).unwrap();
            assert_eq!(retired, usize::from(created));
            if occupied {
                let (secret, _) = create(&alice, "alice/private", window()).unwrap();
                let g = home.governance();
                g.grant(&Grant::deny(
                    g.grant_id(b"secret"),
                    bob.principal(),
                    Rights::of(&[Ability::Enter]),
                    GrantTarget::Branch(secret),
                ))
                .unwrap();
            }
            let refused = create(&bob, "bob/early", old).unwrap_err();
            for refusal in [
                bob.branches().created_environment(old).unwrap_err(),
                refused,
            ] {
                assert!(
                    matches!(refusal, Error::IdempotencyUnknown { .. }),
                    "created={created} occupied={occupied}: {refusal:?}"
                );
                observations.push((refusal.spec(), format!("{refusal:?}")));
            }
        }
    }
    assert!(observations.iter().all(|seen| seen == &observations[0]));
}

#[test]
fn either_submission_order_gives_each_principal_its_own_creation() {
    for order in [["alice", "bob"], ["bob", "alice"]] {
        let home = ram_home();
        // Enrolled alike in both orders, so only the submissions swap.
        let enrolled = ["alice", "bob"].map(|name| (name, principal(&home, name, OWNER)));
        let sessions = order.map(|name| {
            let (_, who) = enrolled.into_iter().find(|(n, _)| *n == name).unwrap();
            home.session(who).unwrap()
        });
        let expected = sessions[0].expected_head().unwrap();
        let ids = [0, 1].map(|at| {
            let branches = sessions[at].branches();
            let fork = branches.fork_environment_keyed(order[at], KEY, expected);
            fork.and_then(Acted::executed).unwrap().0
        });
        assert_ne!(ids[0], ids[1]);
        for at in [0, 1] {
            let branches = sessions[at].branches();
            assert_eq!(branches.created_environment(KEY).unwrap(), ids[at]);
            assert!(matches!(
                branches.fork_environment_keyed(order[at], KEY, expected),
                Ok(Acted::Replayed { .. })
            ));
        }
    }
}
