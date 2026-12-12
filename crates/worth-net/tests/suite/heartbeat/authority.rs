use super::*;

#[test]
fn authority_or_signed_deadline_loss_rejects_a_buffered_report() -> Test {
    for change in ["entry", "inactive", "reactivated", "expired"] {
        let w = World::new()?;
        let mut s = w.server(b"worker")?;
        let mut stream = w.open(&mut s)?;
        stream.submit(&mut s, 1, 2, ReportStatus::Accepted)?;
        let delayed = stream.request(2, 20)?;
        let g = w.home.governance();
        match change {
            "entry" => g.revoke(GrantTarget::Branch(MAIN), g.grant_id(b"worker"))?,
            "expired" => {
                w.clock.advance(Duration::from_secs(30))?;
                assert_eq!(stream.c.lease_deadline(), Some(w.home.clock()?));
            }
            _ => {
                g.deactivate_principal(w.worker)?;
                if change == "reactivated" {
                    g.register_principal(b"worker")?;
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
    let g = w.home.governance();
    g.register_principal(b"denied")?;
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
        Err(worth_query_host::Error::ObservationCapacity)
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
        Err(worth_query_host::Error::InvalidReport)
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
    let g = w.home.governance();
    let left = g.register_principal(b"tenant-left")?;
    let right = g.register_principal(b"tenant-right")?;
    let planner = w.home.session(w.planner)?;
    let ((a, b), _) = planner
        .act::<Place, _>(Run::Fresh, w.planner, None, |d| {
            Ok((
                d.place_principal(left, Worker { assigned: 1 })?,
                d.place_principal(right, Worker { assigned: 2 })?,
            ))
        })?
        .executed()?;
    let mut s = w.server(b"worker")?;
    let mut stream = w.open(&mut s)?;
    let buffered = stream.request(1, 7)?;
    planner
        .act::<Place, _>(Run::Fresh, w.planner, None, |d| d.relate::<Link>(a, b))?
        .executed()?;
    let worker = w.home.session(w.worker)?;
    for row in [a, b] {
        assert!(matches!(
            worker.pin()?.row(row),
            Err(worth_query_host::Error::NotFound(_))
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
        Err(worth_query_host::Error::InvalidReport)
    ));
    let delayed = stream.request(2, 10)?;
    g.revoke(GrantTarget::Branch(MAIN), g.grant_id(b"worker"))?;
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
        Err(worth_query_host::Error::ObservationCapacity)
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
    w.home.governance().deactivate_principal(w.planner)?;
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
        let g = w.home.governance();
        match change {
            "entry" => g.revoke(GrantTarget::Branch(MAIN), g.grant_id(b"worker"))?,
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
