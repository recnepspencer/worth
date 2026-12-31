use super::*;
use worth_query_ops::OpsSessionExt;

fn deny(w: &World) -> Grant {
    Grant::deny(
        worth_query_host::grant_named(b"pause"),
        w.worker,
        Rights::of(&[Ability::Enter]),
        GrantTarget::Branch(MAIN),
    )
}

fn window(w: &World) -> Grant {
    deny(w)
        .starting_at(Timestamp::from_unix_micros(200))
        .expiring_at(Timestamp::from_unix_micros(300))
}

fn pause(w: &World) -> Test {
    let grant = deny(w);
    w.home.govern(|tx| tx.grant(&grant))?;
    w.home.govern(|tx| tx.revoke(grant.target(), grant.id()))?;
    Ok(())
}

#[test]
fn a_removed_deny_revokes_buffered_input_and_queued_output() -> Test {
    for queued in [false, true] {
        let w = World::new()?;
        let mut server = w.server(b"worker")?;
        let mut old = w.open(&mut server)?;
        let frame = old.request(1, 7)?;
        if queued {
            assert_eq!(server.step(old.id, &frame, None)?.queued_frames, 1);
        }
        pause(&w)?;
        old.revoked(&mut server, if queued { &[] } else { &frame })?;
        assert_eq!(
            w.read()?,
            if queued {
                ObservedValue::Fresh {
                    value: Health(7),
                    observed_at: start(),
                }
            } else {
                ObservedValue::Absent
            }
        );
    }
    Ok(())
}

#[test]
fn a_removed_deny_frees_the_reservation_before_the_old_peer_steps() -> Test {
    let w = World::new()?;
    let mut server = w.server(b"worker")?;
    let mut other = w.server(b"planner")?;
    let mut old = w.open(&mut server)?;
    let frame = old.request(1, 7)?;
    pause(&w)?;
    let mut replacement = w.open(&mut other)?;
    old.revoked(&mut server, &frame)?;
    replacement.submit(&mut other, 1, 8, ReportStatus::Accepted)
}

#[test]
fn crossing_both_ends_of_a_deny_window_interrupts_entry() -> Test {
    for installed_before in [true, false] {
        let w = World::new()?;
        if installed_before {
            w.home.govern(|tx| tx.grant(&window(&w)))?;
        }
        let mut server = w.server(b"worker")?;
        let mut old = w.open(&mut server)?;
        let frame = old.request(1, 7)?;
        if !installed_before {
            w.home.govern(|tx| tx.grant(&window(&w)))?;
        }
        w.clock.advance(Duration::from_micros(200))?;
        if installed_before {
            w.home
                .govern(|tx| tx.revoke(GrantTarget::Branch(MAIN), window(&w).id()))?;
        }
        old.revoked(&mut server, &frame)?;
        assert_eq!(w.read()?, ObservedValue::Absent);
        w.open(&mut server)?
            .submit(&mut server, 1, 8, ReportStatus::Accepted)?;
    }
    Ok(())
}

#[test]
fn a_fork_keeps_its_entry_window_after_main_revokes_the_deny() -> Test {
    let w = World::new()?;
    let deny = window(&w);
    w.home.govern(|tx| tx.grant(&deny))?;
    let planner = w.home.session(w.planner)?;
    let fork = worth_query_ops::OpsHome::new(&w.home).fork_environment(&planner, "preview")?;
    w.home.govern(|tx| tx.revoke(deny.target(), deny.id()))?;
    let mut main = w.server(b"worker")?;
    let mut preview = w.on_branch(b"worker", fork)?;
    let mut live = w.open(&mut main)?;
    let mut old = w.open(&mut preview)?;
    let frame = old.request(1, 7)?;
    // Skip the entire inherited deny interval between socket turns.
    w.clock.advance(Duration::from_micros(200))?;
    old.revoked(&mut preview, &frame)?;
    live.submit(&mut main, 1, 8, ReportStatus::Accepted)?;
    w.open(&mut preview)?
        .submit(&mut preview, 1, 9, ReportStatus::Accepted)
}

#[test]
fn entry_loss_is_permanent_whether_or_not_the_deny_was_observed() -> Test {
    for check in [true, false] {
        let w = World::new()?;
        let worker = w.home.session(w.worker)?;
        let stream = worker.enroll_reporter::<Health>(Timestamp::from_unix_micros(1_000))?;
        w.home.govern(|tx| tx.grant(&deny(&w)))?;
        if check {
            assert!(!stream.is_current()?);
        }
        w.home
            .govern(|tx| tx.revoke(GrantTarget::Branch(MAIN), deny(&w).id()))?;
        assert!(!stream.is_current()?);
        assert!(matches!(
            stream.report(1, Health(7).encode_report()?),
            Err(ref e) if e.code() == "HOST_INVALID_REPORT"
        ));
        assert_eq!(worker.report(1, Health(8))?, ReportStatus::Accepted);
    }
    Ok(())
}

#[test]
fn unrelated_membership_never_releases_or_revokes_the_active_owner() -> Test {
    let w = World::new()?;
    let group = w
        .home
        .govern(|tx| tx.set_principal(b"empty-group", true))?
        .0;
    let worker = w.home.session(w.worker)?;
    let mut server = w.server(b"worker")?;
    let mut stream = w.open(&mut server)?;
    for (seq, remove) in [(1, false), (2, true)] {
        let frame = stream.request(seq, 7)?;
        if remove {
            w.home.govern(|tx| tx.set_member(w.worker, group, false))?;
        } else {
            w.home.govern(|tx| tx.set_member(w.worker, group, true))?;
        }
        assert!(matches!(
            worker.report(99, Health(8)),
            Err(ref e) if e.code() == "HOST_INVALID_REPORT"
        ));
        let mut reply = Vec::new();
        server.step(stream.id, &frame, Some(&mut reply))?;
        assert!(stream.c.step(&reply, &mut Vec::new(), start())?.is_empty());
        assert_eq!(
            stream.c.take_report_status(),
            Some((seq, ReportStatus::Accepted))
        );
    }
    Ok(())
}
