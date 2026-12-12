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
