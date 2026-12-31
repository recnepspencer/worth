use super::*;
use worth_query_ops::OpsLiveExt;

#[test]
fn a_new_commit_cannot_defer_a_failed_first_or_authority_read_behind_pacing() {
    use super::super::fixture::{Edit, Held, Part};
    use worth_query_host::{Acted, Run};

    for pace in [
        Pace::debounce(span(1_000_000)),
        Pace::throttle(span(1_000_000), false),
    ] {
        for posture in [false, true] {
            let config =
                super::super::fixture::config().execution(worth_query_open::ExecutionProfile {
                    queries: Some(super::super::fixture::budget(3, u64::MAX)),
                    live_evaluations: Some(super::super::fixture::budget(3, u64::MAX)),
                    ..Default::default()
                });
            let home = open_on(RamMedia::new(&RamDisk::new()), config);
            let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
            let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
            insert(&editor, "first", 1);
            let extra = insert(&editor, "extra", 2);
            if posture {
                deny(&home, &reader);
            }
            let mut page = Held::new(reader.live(PartsByName, pace).unwrap().with_fold(Part::X));
            if posture {
                assert_eq!(page.poll(), Seen::Rows(0));
                home.govern(|tx| {
                    tx.revoke(
                        GrantTarget::Scope(SCOPE),
                        worth_query_host::grant_named(b"reader denied"),
                    )
                })
                .unwrap();
            }
            assert_eq!(
                page.try_poll().unwrap_err().interruption(),
                Some(worth_query_host::Interruption::BudgetExceeded)
            );
            let attempts = page.stats().evaluations;
            assert_eq!(page.poll(), Seen::Pending);
            assert_eq!(page.stats().evaluations, attempts);
            editor
                .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
                    w.delete(extra)
                })
                .and_then(Acted::executed)
                .unwrap();
            assert_eq!(page.poll(), Seen::Rows(1), "{pace:?}, posture {posture}");
            assert_eq!(page.folded().unwrap().count, 1);
            assert_eq!(page.stats().evaluations, attempts + 1);
        }
    }
}

#[test]
fn backoff_starts_at_failure_even_when_a_gate_opens_during_the_read_or_backoff() {
    for window in [4_000, 5_500, 10_000] {
        let (time, _home, editor) = split_clock();
        let mut page = live(&editor, Pace::debounce(span(window)));
        time.fail_at.store(5_000_000, SeqCst);
        assert_eq!(page.poll(), Seen::Pending);
        assert_eq!(page.stats().evaluations, 1);
        assert_eq!(
            page.next_wake().unwrap().get(),
            if window == 5_500 { 5_500 } else { 6_000 }
        );
        for now in [5_000, 5_500, 5_999] {
            time.nanos.store(now * 1_000, SeqCst);
            assert_eq!(page.poll(), Seen::Pending);
            assert_eq!(page.stats().evaluations, 1);
        }
        assert_eq!(page.next_wake().unwrap().get(), 6_000);
        time.nanos.store(6_000_000, SeqCst);
        assert_eq!(page.poll(), Seen::Rows(0));
        assert_eq!(page.stats().evaluations, 2);
        assert_eq!(
            page.next_wake().map(|t| t.get()),
            (window > 6_000).then_some(window)
        );
    }
}

#[test]
fn an_unreachable_native_deadline_is_refused_before_the_first_page() {
    // The first deadline is out of range directly. In the second case
    // only the debounce fits, with the failed read's backoff beyond it.
    for (remaining, attempts) in [(999, 0), (50_000, 1)] {
        let (time, _home, editor) = split_clock();
        let now = u64::MAX - remaining;
        time.nanos.store(now, SeqCst);
        if attempts == 1 {
            time.fail_at.store(now, SeqCst);
        }
        let mut page = live(&editor, Pace::debounce(span(1)));
        let error = page.try_poll().unwrap_err();
        assert!(
            matches!(worth_query_runtime::error_into_inner(error), worth_query_runtime::ErrorInner::Relational(e)
            if matches!(*e, worth_relational::Error::Signal(worth_signal::Error::TimeOverflow)))
        );
        assert_eq!(page.stats().evaluations, attempts);
        assert_eq!(page.next_wake(), None);
    }
}

#[test]
fn an_overflowing_retry_preserves_forced_refresh_after_delivery() {
    for pace in [Pace::immediate(), Pace::debounce(span(1))] {
        let (time, home, editor) = split_clock();
        let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
        insert(&editor, "first", 1);
        deny(&home, &reader);
        let now = u64::MAX - 50_000;
        time.nanos.store(now, SeqCst);
        let mut page = live(&reader, pace);
        assert_eq!(page.poll(), Seen::Rows(0));

        home.govern(|tx| {
            tx.revoke(
                GrantTarget::Scope(SCOPE),
                worth_query_host::grant_named(b"reader denied"),
            )
        })
        .unwrap();
        time.fail_at.store(now, SeqCst);
        for _ in 0..2 {
            let error = page.try_poll().unwrap_err();
            assert!(
                matches!(worth_query_runtime::error_into_inner(error), worth_query_runtime::ErrorInner::Relational(e)
                if matches!(*e, worth_relational::Error::Signal(worth_signal::Error::TimeOverflow)))
            );
            assert_eq!(page.next_wake(), None);
            assert_eq!(page.stats().evaluations, 2);
        }

        insert(&editor, "second", 2);
        assert_eq!(page.poll(), Seen::Rows(2));
        assert_eq!(page.stats().evaluations, 3);
    }
}

#[test]
fn hidden_commits_beside_a_poll_refused_at_any_step_are_told_as_none() {
    tells_nothing_hidden(told_beside_a_hidden_part);
}

#[test]
fn display_withdraws_before_gesture_deferral_and_at_each_read_boundary() {
    use super::super::live_frames::{install, offered};
    use worth_query_decl::lowering::Disclosed;
    use worth_query_decl::Ability;
    use worth_query_host::{Accepted, DisplayFrame, MAIN};
    for boundary in 0..3 {
        let (_clock, home, editor, reader) = reading();
        let row = insert(&editor, "priced", 3);
        grant(
            &home,
            ("sensitive", reader.principal()),
            &[Ability::ReadSensitive],
            GrantTarget::Scope(SCOPE),
        );
        let mut d = reader.live_display().unwrap();
        install(&mut d);
        assert_eq!(
            d.shown().unwrap().pin().view(row).unwrap().cost.present(),
            Some(30)
        );
        insert(&editor, "other", 2);
        let held = offered(&mut d);
        if boundary == 0 {
            home.govern(|tx| {
                tx.revoke(
                    GrantTarget::Scope(SCOPE),
                    worth_query_host::grant_named(b"sensitive"),
                )
            })
            .unwrap();
            assert!(matches!(d.poll().unwrap(), DisplayFrame::Withdrawn));
            assert!(d.shown().is_none());
            let next = offered(&mut d);
            assert_eq!(d.accept(held).unwrap(), Accepted::Superseded);
            assert_eq!(
                next.shown().pin().view(row).unwrap().cost,
                Disclosed::Withheld
            );
        } else {
            home.govern(|tx| {
                tx.grant(&Grant::deny(
                    worth_query_host::grant_named(b"enter denied"),
                    reader.principal(),
                    Rights::of(&[Ability::Enter]),
                    GrantTarget::Branch(MAIN),
                ))
            })
            .unwrap();
            if boundary == 1 {
                assert!(held.shown().pin().view(row).is_err());
                assert!(d.withdrawn().unwrap());
            } else {
                assert_eq!(d.accept(held).unwrap(), Accepted::Withdrawn);
            }
            assert!(d.shown().is_none());
        }
    }
}
