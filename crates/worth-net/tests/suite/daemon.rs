use super::bank::*;
use bank_program::Update;
use std::time::Duration;
use worth_net::*;
use worth_query_host::{MissedTicks, Run, Temporal, TickSpan, MAIN};

#[test]
fn due_schedules_run_and_shutdown_drains_before_close() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let mut d = WorthNetDaemon::new(w.server(&server, &client, b"reader")?)?;
    let period = TickSpan::new(1_000_000).ok_or("invalid interval")?;
    w.home
        .session(w.author)?
        .act::<Update, _>(Run::Fresh, w.author, None, |draft| {
            draft.schedule::<Update>(
                b"rates",
                Temporal::Interval {
                    period,
                    missed: MissedTicks::CatchUpAll,
                },
            )
        })?
        .executed()?;
    let due = w.home.next_wake(MAIN)?.ok_or("missing schedule")?;
    assert!(!d.pump()?);
    assert_eq!(w.home.next_wake(MAIN)?, Some(due));
    w.clock.advance(Duration::from_secs(1))?;
    assert!(!d.pump()?);
    assert!(w.home.next_wake(MAIN)?.is_some_and(|t| t > due));
    let (id, mut c, _) = open(d.server(), &server, &client, None)?;
    c.credit(LIVE, 1)?;
    send(&mut c, d.server(), id)?;
    w.balance(999)?;
    assert_eq!(d.server().step(id, &[], None)?.queued_frames, 1);
    d.shutdown().request()?;
    assert!(!d.pump()?);
    assert!(matches!(d.server().connect(), Err(Error::Draining)));
    assert!(matches!(
        read(&mut c, d.server(), id)?,
        WorthFrame::Delta { .. }
    ));
    assert_eq!(w.home.census()?.total(), 0);
    assert!(d.pump()?);
    assert!(w.home.session(w.reader).is_err());
    Ok(())
}

#[test]
fn listener_accepts_and_wakes_a_parked_tls_subscription() -> Test {
    use bank_program::Board;
    use std::io::Read;
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let s = w.server(&server, &client, b"reader")?;
    let mut c = Client::new(
        client.identity(&server)?,
        "localhost".try_into()?,
        s.verifying_key(),
    )?;
    c.subscribe(ProjectionStream::<Board>::new(Vec::new()), None)?;
    c.credit(LIVE, 1)?;
    let d = WorthNetDaemon::new(s)?;
    let stop = d.shutdown();
    let listener = mio::net::TcpListener::bind("127.0.0.1:0".parse()?)?;
    let mut socket = std::net::TcpStream::connect(listener.local_addr()?)?;
    socket.set_read_timeout(Some(Duration::from_secs(5)))?;
    socket.set_write_timeout(Some(Duration::from_secs(5)))?;
    let worker = std::thread::spawn(move || d.serve(listener));
    let outcome = (|| -> Test {
        let mut buf = [0; 16384];
        c.step(&[], &mut socket, now())?;
        for _ in 0..24 {
            let n = socket.read(&mut buf)?;
            if n == 0 {
                break;
            }
            let frames = c.step(buf.get(..n).ok_or("read overflow")?, &mut socket, now())?;
            if let [WorthFrame::Reset { .. }] = frames.as_slice() {
                w.balance(74)?;
            }
            if let [WorthFrame::Delta { .. }] = frames.as_slice() {
                return Ok(());
            }
        }
        Err("listener did not deliver the change".into())
    })();
    stop.request()?;
    worker.join().map_err(|_| "listener failed")??;
    outcome?;
    assert!(w.home.session(w.reader).is_err());
    Ok(())
}

#[test]
fn maintenance_collects_an_expired_unattached_upload() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let mut d = WorthNetDaemon::new(w.server(&server, &client, b"reader")?)?;
    let owner = w.home.session(w.author)?;
    let mut writer = owner.blobs().writer()?;
    writer.push(&[8; 4096])?;
    writer.commit()?;
    w.clock.advance(Duration::from_secs(86401))?;
    assert!(!d.pump()?);
    let after = w
        .home
        .storage()
        .reclaim_within_budget(worth_query_host::ReclaimLimits::UNBOUNDED)?;
    assert_eq!(after.objects_removed, 0);
    Ok(())
}
