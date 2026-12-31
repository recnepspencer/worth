use super::*;
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsSessionExt;

#[test]
fn authority_or_signed_deadline_loss_rejects_a_buffered_report() -> Test {
    for change in ["entry", "inactive", "reactivated", "expired"] {
        let w = World::new()?;
        let mut s = w.server(b"worker")?;
        let mut stream = w.open(&mut s)?;
        stream.submit(&mut s, 1, 2, ReportStatus::Accepted)?;
        let delayed = stream.request(2, 20)?;
        let g = worth_query_ops::OpsHome::new(&w.home).governance();
        match change {
            "entry" => w
                .home
                .govern(|tx| {
                    tx.revoke(
                        GrantTarget::Branch(MAIN),
                        worth_query_host::grant_named(b"worker"),
                    )
                })
                .map(|_| ())?,
            "expired" => {
                w.clock.advance(Duration::from_secs(30))?;
                assert_eq!(stream.c.lease_deadline(), Some(w.home.clock()?));
            }
            _ => {
                g.deactivate_principal(w.worker)?;
                if change == "reactivated" {
                    w.home.govern(|tx| tx.set_principal(b"worker", true))?;
                }
            }
        }
        stream.revoked(&mut s, &delayed)?;
        assert!(!matches!(
            w.read()?,
            ObservedValue::Fresh {
                value: Health(20),
                ..
            }
        ));
    }
    Ok(())
}

#[test]
fn denied_enrollment_does_not_distinguish_absence_occupancy_or_capacity() -> Test {
    let w = World::new()?;
    w.home.govern(|tx| tx.set_principal(b"denied", true))?;
    let mut s = w.server(b"denied")?;
    let denied = |server: &mut Server| -> Test {
        let err = w.open(server).err().ok_or("denied enrollment accepted")?;
        assert!(matches!(
            err.downcast_ref::<Error>(),
            Some(Error::Unauthorized)
        ));
        Ok(())
    };
    denied(&mut s)?;
    let mut worker = w.server(b"worker")?;
    let reserved = w.open(&mut worker)?;
    denied(&mut s)?;
    worker.disconnect(reserved.id);
    w.home.session(w.worker)?.report(1, Health(2))?;
    denied(&mut s)?;
    assert!(matches!(
        w.home.session(w.planner)?.report(1, Health(3)),
        Err(ref e) if e.code() == "HOST_OBSERVATION_CAPACITY"
    ));
    w.clock.advance(Duration::from_secs(1))?;
    denied(&mut s)
}

#[test]
fn deregistration_releases_exclusive_ownership_without_resetting_the_floor() -> Test {
    let w = World::new()?;
    let local = w.home.session(w.worker)?;
    let mut server = w.server(b"worker")?;
    let mut stream = w.open(&mut server)?;
    stream.submit(&mut server, 12, 3, ReportStatus::Accepted)?;
    assert!(matches!(
        local.report(13, Health(9)),
        Err(ref e) if e.code() == "HOST_INVALID_REPORT"
    ));
    assert_eq!(local.report(1, Load(20))?, ReportStatus::Accepted);
    stream.c.unsubscribe()?;
    let mut request = Vec::new();
    stream.c.step(&[], &mut request, start())?;
    assert!(
        server
            .step(stream.id, &request, Some(&mut Vec::new()))?
            .closed
    );
    assert_eq!(local.report(12, Health(3))?, ReportStatus::Duplicate);
    assert_eq!(local.report(13, Health(9))?, ReportStatus::Accepted);
    Ok(())
}

#[test]
fn queued_receipt_is_purged_if_replaced_even_after_the_new_peer_closes() -> Test {
    let w = World::new()?;
    let mut s = w.server(b"worker")?;
    let mut old = w.open(&mut s)?;
    let frame = old.request(1, 8)?;
    assert_eq!(s.step(old.id, &frame, None)?.queued_frames, 1);
    let new = w.open(&mut s)?;
    s.disconnect(new.id);
    old.revoked(&mut s, &[])?;
    assert_eq!(
        w.home.session(w.worker)?.report(1, Health(8))?,
        ReportStatus::Duplicate
    );
    Ok(())
}

#[test]
fn the_same_worker_has_independent_streams_and_floors_on_two_branches() -> Test {
    let w = World::new()?;
    let planner = w.home.session(w.planner)?;
    let fork = planner.branches().create("fork")?;
    let mut main = w.server(b"worker")?;
    let mut other = w.on_branch(b"worker", fork)?;
    let mut a = w.open(&mut main)?;
    let mut b = w.open(&mut other)?;
    a.submit(&mut main, 10, 4, ReportStatus::Accepted)?;
    b.submit(&mut other, 1, 99, ReportStatus::Accepted)?;
    a.submit(&mut main, 11, 5, ReportStatus::Accepted)?;
    planner.branches().switch(fork)?;
    assert!(matches!(
        planner.observed(w.worker)?,
        ObservedValue::Fresh {
            value: Health(99),
            ..
        }
    ));
    assert!(matches!(
        w.read()?,
        ObservedValue::Fresh {
            value: Health(5),
            ..
        }
    ));
    Ok(())
}

#[test]
fn hidden_edges_do_not_revoke_an_enter_only_reporter() -> Test {
    let w = World::new()?;
    let left = w
        .home
        .govern(|tx| tx.set_principal(b"tenant-left", true))?
        .0;
    let right = w
        .home
        .govern(|tx| tx.set_principal(b"tenant-right", true))?
        .0;
    let planner = w.home.session(w.planner)?;
    let PlaceOut::Placed(a) = planner
        .act(Run::fresh(Place {
            op: PlaceOp::PlacePrincipal {
                who: InlineBytes::new(left.to_le_bytes())?,
                assigned: 1,
            },
        }))?
        .executed()?
        .0
    else {
        return Err("expected placed worker".into());
    };
    let PlaceOut::Placed(b) = planner
        .act(Run::fresh(Place {
            op: PlaceOp::PlacePrincipal {
                who: InlineBytes::new(right.to_le_bytes())?,
                assigned: 2,
            },
        }))?
        .executed()?
        .0
    else {
        return Err("expected placed worker".into());
    };
    let mut s = w.server(b"worker")?;
    let mut stream = w.open(&mut s)?;
    let buffered = stream.request(1, 7)?;
    planner
        .act(Run::fresh(Place {
            op: PlaceOp::Relate { from: a, to: b },
        }))?
        .executed()?;
    let worker = w.home.session(w.worker)?;
    for row in [a, b] {
        assert!(matches!(
            worker.pin()?.row(row),
            Err(ref e) if e.not_found().is_some()
        ));
    }
    let mut reply = Vec::new();
    s.step(stream.id, &buffered, Some(&mut reply))?;
    assert!(stream.c.step(&reply, &mut Vec::new(), start())?.is_empty());
    assert_eq!(
        stream.c.take_report_status(),
        Some((1, ReportStatus::Accepted))
    );
    assert!(matches!(
        worker.report(2, Health(3)),
        Err(ref e) if e.code() == "HOST_INVALID_REPORT"
    ));
    let delayed = stream.request(2, 10)?;
    w.home.govern(|tx| {
        tx.revoke(
            GrantTarget::Branch(MAIN),
            worth_query_host::grant_named(b"worker"),
        )
    })?;
    stream.revoked(&mut s, &delayed)
}

fn full(w: &World, server: &mut Server) -> Test {
    let error = w.open(server).err().ok_or("overbooked enrollment")?;
    assert!(matches!(error.downcast_ref::<Error>(), Some(Error::Busy)));
    Ok(())
}

#[test]
fn enrollment_reserves_one_slot_until_release_or_registration_loss() -> Test {
    let w = World::new()?;
    let mut s = w.server(b"worker")?;
    let mut other = w.server(b"planner")?;
    let old = w.open(&mut s)?;
    assert_eq!(w.read()?, ObservedValue::Absent);
    full(&w, &mut other)?;
    assert!(matches!(
        w.home.session(w.planner)?.report(1, Health(1)),
        Err(ref e) if e.code() == "HOST_OBSERVATION_CAPACITY"
    ));
    let replacement = w.open(&mut s)?;
    s.disconnect(old.id);
    full(&w, &mut other)?;
    s.disconnect(replacement.id);
    let mut planner = w.open(&mut other)?;
    planner.submit(&mut other, 1, 2, ReportStatus::Accepted)?;
    other.disconnect(planner.id);
    w.clock.advance(Duration::from_secs(1))?;
    full(&w, &mut s)?;
    worth_query_ops::OpsHome::new(&w.home)
        .governance()
        .deactivate_principal(w.planner)?;
    w.open(&mut s)?.submit(&mut s, 1, 3, ReportStatus::Accepted)
}

#[test]
fn an_unused_reservation_cannot_outlive_its_authority() -> Test {
    for change in ["entry", "inactive", "expired"] {
        let w = World::new()?;
        let mut s = w.server(b"worker")?;
        let mut other = w.server(b"planner")?;
        let mut old = w.open(&mut s)?;
        let delayed = old.request(1, 7)?;
        let g = worth_query_ops::OpsHome::new(&w.home).governance();
        match change {
            "entry" => w
                .home
                .govern(|tx| {
                    tx.revoke(
                        GrantTarget::Branch(MAIN),
                        worth_query_host::grant_named(b"worker"),
                    )
                })
                .map(|_| ())?,
            "inactive" => g.deactivate_principal(w.worker)?,
            _ => w.clock.advance(Duration::from_secs(30))?,
        }
        let mut planner = w.open(&mut other)?;
        old.revoked(&mut s, &delayed)?;
        planner.submit(&mut other, 1, 5, ReportStatus::Accepted)?;
    }
    Ok(())
}

#[test]
fn closed_home_is_a_host_failure_without_a_revocation_or_receipt() -> Test {
    let w = World::new()?;
    let mut s = w.server(b"worker")?;
    let mut stream = w.open(&mut s)?;
    let buffered = stream.request(1, 7)?;
    w.home.close()?;
    let mut reply = Vec::new();
    assert!(matches!(s.step(stream.id, &buffered, Some(&mut reply)),
        Err(Error::Host(error)) if error.is_fatal()));
    assert!(reply.is_empty());
    Ok(())
}

fn reissue_entry(w: &World) -> Test {
    let id = worth_query_host::grant_named(b"worker");
    let target = GrantTarget::Branch(MAIN);
    w.home.govern(|tx| tx.revoke(target, id))?;
    w.home.govern(|tx| {
        tx.grant(&Grant::allow(
            id,
            w.worker,
            Rights::of(&[Ability::Enter]),
            target,
        ))
    })?;
    Ok(())
}

#[test]
fn reissued_entry_cannot_revive_a_buffered_report_or_reset_its_floor() -> Test {
    let w = World::new()?;
    let mut s = w.server(b"worker")?;
    let mut old = w.open(&mut s)?;
    old.submit(&mut s, 4, 9, ReportStatus::Accepted)?;
    let delayed = old.request(5, 7)?;
    reissue_entry(&w)?;
    old.revoked(&mut s, &delayed)?;
    let mut fresh = w.open(&mut s)?;
    fresh.submit(&mut s, 4, 9, ReportStatus::Duplicate)?;
    fresh.submit(&mut s, 5, 8, ReportStatus::Accepted)
}

#[test]
fn reissued_entry_releases_an_unused_reservation_before_the_old_peer_steps() -> Test {
    let w = World::new()?;
    let mut s = w.server(b"worker")?;
    let mut other = w.server(b"planner")?;
    let mut old = w.open(&mut s)?;
    let delayed = old.request(1, 7)?;
    reissue_entry(&w)?;
    let mut replacement = w.open(&mut other)?;
    old.revoked(&mut s, &delayed)?;
    replacement.submit(&mut other, 1, 8, ReportStatus::Accepted)?;
    assert_eq!(w.read()?, ObservedValue::Absent);
    Ok(())
}

#[test]
fn reissued_entry_fences_host_delivery_and_report_admission_independently() -> Test {
    let w = World::new()?;
    let worker = w.home.session(w.worker)?;
    let until = Timestamp::from_unix_micros(1_000_000);
    let old = worker.enroll_reporter::<Health>(until)?;
    assert!(old.is_current()?);
    reissue_entry(&w)?;
    assert!(!old.is_current()?);
    assert!(matches!(
        old.report(1, Health(7).encode_report()?),
        Err(ref e) if e.code() == "HOST_INVALID_REPORT"
    ));
    assert_eq!(w.read()?, ObservedValue::Absent);
    assert_eq!(worker.report(1, Health(8))?, ReportStatus::Accepted);
    Ok(())
}

#[test]
fn delegated_group_entry_tracks_membership_and_parent_but_ignores_row_grants() -> Test {
    let w = World::new()?;
    let branch = GrantTarget::Branch(MAIN);
    let enter = Rights::of(&[Ability::Enter]);
    let group = w.home.govern(|tx| tx.set_principal(b"group", true))?.0;
    let parent = Grant::allow(
        worth_query_host::grant_named(b"parent"),
        w.planner,
        enter,
        branch,
    )
    .delegable();
    w.home.govern(|tx| tx.grant(&parent))?;
    w.home.govern(|tx| {
        tx.grant(
            &Grant::allow(worth_query_host::grant_named(b"team"), group, enter, branch)
                .delegated_from(parent.id()),
        )
    })?;
    w.home.govern(|tx| tx.set_member(w.worker, group, true))?;
    w.home
        .govern(|tx| tx.revoke(branch, worth_query_host::grant_named(b"worker")))?;
    let worker = w.home.session(w.worker)?;
    let until = Timestamp::from_unix_micros(1_000_000);
    let old = worker.enroll_reporter::<Health>(until)?;
    w.home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"row"),
            w.worker,
            Rights::of(&[Ability::Read]),
            GrantTarget::Entity(w.worker),
        ))
    })?;
    assert!(old.is_current()?);
    w.home.govern(|tx| tx.set_member(w.worker, group, false))?;
    w.home.govern(|tx| tx.set_member(w.worker, group, true))?;
    assert!(!old.is_current()?);
    let current = worker.enroll_reporter::<Health>(until)?;
    w.home.govern(|tx| tx.revoke(branch, parent.id()))?;
    w.home.govern(|tx| tx.grant(&parent))?;
    assert!(!current.is_current()?);
    assert!(worker.enroll_reporter::<Health>(until)?.is_current()?);
    Ok(())
}
