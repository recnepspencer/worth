use super::*;
use worth_query_ops::ReadHeadOpsExt;

#[test]
fn a_stop_at_any_unit_keeps_nothing_and_a_declined_answer_is_kept() {
    for (weight, answer) in [(40, Answered(4)), (-9, BECAUSE_NINE)] {
        let (ran, home, s) = world(32);
        let good = goods(&s, 1)[0];
        weigh(&s, good, weight);
        let asked = Quoting::Through(good, 4);
        let (_, control) = {
            let (_, _home, other) = world(32);
            let good = goods(&other, 1)[0];
            weigh(&other, good, weight);
            bounded(&other, &Quoting::Through(good, 4), 1 << 20).unwrap()
        };
        assert!(control >= 5, "each recipe costs a unit");
        for units in 0..control {
            let stop = bounded(&s, &asked, units).unwrap_err().interruption();
            let expected = match units {
                0 => worth_query_host::Interruption::Cancelled,
                _ => worth_query_host::Interruption::BudgetExceeded,
            };
            assert_eq!(stop, Some(expected), "{units} of {control}");
            assert_eq!(
                worth_query_ops::OpsHome::new(&home)
                    .memo_stats()
                    .unwrap()
                    .resident,
                0
            );
            let stats = worth_query_ops::OpsHome::new(&home)
                .diagnostics()
                .reading_stats();
            assert_eq!((stats.staged, stats.answer_bytes), (0, 0));
        }
        ran.take();
        let pin = s.pin().unwrap();
        let sample = || {
            worth_query_ops::OpsHome::new(&home)
                .diagnostics()
                .question_stats::<Quote>(&pin, Some(&asked))
                .unwrap()
        };
        let before = sample();
        assert_eq!(bounded(&s, &asked, control).unwrap().0, answer);
        assert_eq!(ran.take(), [4, 3, 2, 1, 0]);
        assert_eq!(ask(&s, &asked), answer);
        assert_eq!(ran.take(), NOTHING);
        let work = sample()
            .since(before)
            .unwrap()
            .settlement
            .attempts
            .canonical;
        assert_eq!(
            (work.executions, work.declined, work.replays),
            (1, u64::from(weight < 0), 1)
        );
    }
}

#[test]
fn a_recipe_that_hides_its_own_stop_takes_every_answer_it_was_given_with_it() {
    let (ran, home, s) = world(32);
    let good = goods(&s, 1)[0];
    let pin = s.pin().unwrap();
    let sample = || {
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .question_stats::<Quote>(&pin, None)
            .unwrap()
    };
    let start = sample();
    for asked in [Quoting::Deaf, Quoting::DeafAfter(good)] {
        let refused = bounded(&s, &asked, 1 << 20).unwrap_err();
        assert_eq!(
            refused.interruption(),
            Some(worth_query_host::Interruption::BudgetExceeded)
        );
        assert_eq!(
            worth_query_ops::OpsHome::new(&home)
                .memo_stats()
                .unwrap()
                .resident,
            0
        );
        let stats = worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .reading_stats();
        assert_eq!((stats.staged, stats.answer_bytes), (0, 0));
    }
    let attempts = sample().since(start).unwrap().settlement.attempts.canonical;
    assert_eq!(
        (attempts.stopped, attempts.executions, attempts.discarded),
        (2, 1, 1)
    );
    ran.take();
    assert_eq!(ask(&s, &Quoting::Band(good, 0)), Answered(0));
    assert_eq!(ran.take(), [0], "the band was not kept either");
}

#[test]
fn one_of_five_thousand_answers_changes_without_a_look_at_the_others() {
    let (ran, home, s) = world(6_000);
    let ids = goods(&s, 2);
    let asked = Quoting::Wide(ids[0], ids[1]);
    assert_eq!(ask(&s, &asked), Answered(0));
    assert_eq!(ran.take().len(), 5_001);
    let before = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .reading_stats();
    weigh(&s, ids[0], 8);
    let probes = || {
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .lookup_probes
    };
    let initial = probes();
    assert_eq!(ask(&s, &asked), Answered(0));
    let used = probes() - initial;
    assert!(used <= 6, "one changed child took {used} memo lookups");
    assert_eq!(ran.take(), [2_500]);
    let after = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .reading_stats();
    assert_eq!(after.compared - before.compared, 1);
    assert_eq!(after.marked - before.marked, 2);
}

#[test]
fn an_evicted_leaf_comes_back_alone_and_then_serves_every_branch_cold() {
    let disk = RamDisk::new();
    let ran = Ran::default();
    let home = ran.open(&disk, entries(3));
    let who = principal(&home, "editor", OWNER);
    let s = home.session(who).unwrap();
    let ids = goods(&s, 2);
    let asked = Quoting::Through(ids[0], 2);
    assert_eq!(ask(&s, &asked), Answered(0));
    assert_eq!(ask(&s, &Quoting::Band(ids[1], 9)), Answered(0));
    ran.take();
    let saved = home.persist::<Quote>(&s.pin().unwrap(), &asked).unwrap();
    assert_eq!((saved, ran.take()), (Answered(0), vec![0]));
    drop(s);
    home.close().unwrap();
    drop(home);

    let home = ran.open(&disk, entries(32));
    let s = home.session(who).unwrap();
    let steady = || {
        assert_eq!(ask(&s, &asked), Answered(0));
        assert_eq!(ran.take(), NOTHING);
    };
    steady();
    let branch = s.branches().create("other").unwrap();
    s.branches().switch(branch).unwrap();
    weigh(&s, ids[1], 100);
    steady();
    s.branches().switch(MAIN).unwrap();
    s.branches().merge_branch(branch, None, None).unwrap();
    steady();
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    steady();
}

/// The child answers as before, so its parent would stand. The reader's
/// grant ends while the child is being asked again.
#[test]
fn an_equal_answer_revoked_while_it_was_checked_is_refused_and_leaves_no_trace() {
    let (ran, home, s) = world(32);
    let good = goods(&s, 1)[0];
    let reader = entrant(&home, "reader");
    grant(&home, ("window", reader), OWNER, GrantTarget::Scope(SCOPE));
    let reader = home.session(reader).unwrap();
    let asked = Quoting::Through(good, 1);
    let pin = reader.pin().unwrap();
    assert_eq!(pin.demand::<Quote>(&asked).unwrap(), Answered(0));
    drop(pin);
    weigh(&s, good, 7);
    ran.take();
    let pin = reader.pin().unwrap();
    let trace = || {
        let memo = worth_query_ops::OpsHome::new(&home).memo_stats().unwrap();
        let stats = worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .reading_stats();
        (memo.hits, memo.resident, stats.answer_bytes, stats.staged)
    };
    let before = trace();
    let refused = ran.hold.during(
        || pin.demand::<Quote>(&asked),
        || {
            let window = worth_query_host::grant_named(b"window");
            home.govern(|tx| tx.revoke(GrantTarget::Scope(SCOPE), window))
                .unwrap();
        },
    );
    assert!(
        matches!(refused, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"),
        "{refused:?}"
    );
    assert_eq!(ran.take(), [0], "its parent never ran");
    assert_eq!(trace(), before);
}

#[test]
fn a_declared_question_requires_exactly_one_recipe_at_open() {
    for copies in [0, 2] {
        let disk = RamDisk::new();
        let mut builder =
            worth_query_open::HomeBuilder::<Tariff>::new(RamMedia::new(&disk), config());
        for _ in 0..copies {
            builder = builder.bind_recipe::<Quote>(|_, _| Ok(0));
        }
        assert!(matches!(
            builder.open(),
            Err(ref __e) if __e.code() == "HOST_RECIPE_BINDING"));
    }
}

#[test]
fn parent_persists_a_work_refusal_but_cannot_hide_or_save_a_work_stop() {
    let disk = RamDisk::new();
    let ran = Ran::default();
    let config = || {
        entries(16).execution(worth_query_open::ExecutionProfile {
            managed_jobs: budget(1 << 20, 1 << 24),
            ..Default::default()
        })
    };
    let home = ran.open(&disk, config());
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let good = goods(&s, 1)[0];
    weigh(&s, good, -9);
    let decline = Quoting::Through(good, 1);
    let stop = Quoting::Through(good, 2);
    assert_eq!(
        home.persist::<Quote>(&s.pin().unwrap(), &decline).unwrap(),
        BECAUSE_NINE
    );
    assert_eq!(ran.take(), [1, 0]);
    assert_eq!(ask(&s, &decline), BECAUSE_NINE);
    assert_eq!(ran.take(), NOTHING);
    drop(s);
    home.close().unwrap();
    drop(home);

    let home = ran.open(&disk, config());
    let s = home.session(who).unwrap();
    assert_eq!(ask(&s, &decline), BECAUSE_NINE);
    assert_eq!(ran.take(), NOTHING);
    weigh(&s, good, -99);
    for _ in 0..2 {
        let err = home.persist::<Quote>(&s.pin().unwrap(), &stop).unwrap_err();
        assert_eq!(
            err.interruption(),
            Some(worth_query_host::Interruption::BudgetExceeded)
        );
        assert!(ran.take().contains(&0));
    }
    drop(s);
    home.close().unwrap();
    drop(home);
    let home = ran.open(&disk, config());
    let s = home.session(who).unwrap();
    assert_eq!(
        s.pin()
            .unwrap()
            .with_job(|job| job.ask::<Quote>(&stop))
            .unwrap_err()
            .interruption(),
        Some(worth_query_host::Interruption::BudgetExceeded)
    );
    assert!(ran.take().contains(&0));
}
