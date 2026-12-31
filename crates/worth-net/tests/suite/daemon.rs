use super::bank::*;
use bank_program::Update;
use std::time::Duration;
use worth_net::*;
use worth_query_host::{Run, TickSpan, MAIN};
use worth_query_ops::OpsDraftExt;
use worth_query_ops::{MissedTicks, Temporal};

#[test]
fn due_schedules_run_and_shutdown_drains_before_close() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let mut d = WorthNetDaemon::new(w.server(&server, &client, b"reader")?)?;
    let period = TickSpan::new(1_000_000).ok_or("invalid interval")?;
    w.home
        .session(w.author)?
        .act(Run::fresh(w.author, Update {}), |draft, _| {
            draft.schedule::<Update>(
                b"rates",
                Temporal::Interval {
                    period,
                    missed: MissedTicks::CatchUpAll,
                },
            )
        })?
        .executed()?;
    let activation = worth_query_ops::OpsHome::new(&w.home)
        .next_wake(MAIN)?
        .ok_or("missing activation")?;
    assert_eq!(activation.get(), 100);
    assert!(!d.pump()?);
    let due = worth_query_ops::OpsHome::new(&w.home)
        .next_wake(MAIN)?
        .ok_or("missing schedule")?;
    assert_eq!(due.get(), activation.get() + period.get());
    w.clock.advance(Duration::from_secs(1))?;
    assert!(!d.pump()?);
    assert!(worth_query_ops::OpsHome::new(&w.home)
        .next_wake(MAIN)?
        .is_some_and(|t| t > due));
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
    assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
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
    let mut writer = owner.blob_writer()?;
    writer.push(&[8; 4096])?;
    writer.commit()?;
    w.clock.advance(Duration::from_secs(86401))?;
    assert!(!d.pump()?);
    let after = worth_query_ops::OpsHome::new(&w.home)
        .reclaim_within_budget(worth_query_ops::ReclaimLimits::UNBOUNDED)?;
    assert_eq!(after.objects_removed, 0);
    Ok(())
}

fn network_peer(
    addr: std::net::SocketAddr,
    server: &Keys,
    device: &Keys,
    key: Vec<u8>,
) -> Test<(Client, std::net::TcpStream)> {
    use bank_program::Board;
    use std::io::Read;
    let mut socket = std::net::TcpStream::connect(addr)?;
    socket.set_read_timeout(Some(Duration::from_secs(5)))?;
    socket.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut c = Client::new(device.identity(server)?, "localhost".try_into()?, key)?;
    c.subscribe(ProjectionStream::<Board>::new(Vec::new()), None)?;
    c.step(&[], &mut socket, now())?;
    let mut buf = [0; 16384];
    loop {
        let n = socket.read(&mut buf)?;
        if n == 0 {
            return Err("disconnected before reset".into());
        }
        let frames = c.step(buf.get(..n).ok_or("read overflow")?, &mut socket, now())?;
        if matches!(frames.as_slice(), [WorthFrame::Reset { .. }]) {
            return Ok((c, socket));
        }
    }
}

#[test]
fn busy_socket_cannot_starve_another_readers_revocation_or_listener_shutdown() -> Test {
    use bank_program::Board;
    use std::io::{Read, Write};
    let w = World::new()?;
    let server = Keys::new()?;
    let devices = [Keys::new()?, Keys::new()?];
    let [busy, reader] = &devices;
    let writer = busy.cert.clone();
    let mut s = Server::new(
        w.home.clone(),
        server.trust(&devices)?,
        move |der| {
            Some(if der == writer.as_ref() {
                caller(b"author")
            } else {
                caller(b"reader")
            })
        },
        [11; 32],
        4,
    )?;
    s.register::<Board>(|_| Some(Board))?;
    let key = s.verifying_key();
    let daemon = WorthNetDaemon::new(s)?;
    let listener = mio::net::TcpListener::bind("127.0.0.1:0".parse()?)?;
    let addr = listener.local_addr()?;
    let shutdown = daemon.shutdown();
    let worker = std::thread::spawn(move || daemon.serve(listener));
    let result = (|| -> Test {
        let (mut noisy, mut source) = network_peer(addr, &server, busy, key.clone())?;
        let (mut client, mut socket) = network_peer(addr, &server, reader, key)?;
        // Queue far more records than can fit in one service turn.
        let mut burst = Vec::new();
        for _ in 0..512 {
            noisy.renew()?;
            noisy.step(&[], &mut burst, now())?;
        }
        source.write_all(&burst)?;
        worth_query_ops::OpsHome::new(&w.home)
            .governance()
            .deactivate_principal(w.reader)?;
        let mut buf = [0; 2048];
        loop {
            let n = socket.read(&mut buf)?;
            if n == 0 {
                return Err("revocation was lost".into());
            }
            let frames = client.step(buf.get(..n).ok_or("read overflow")?, &mut socket, now())?;
            if !frames.is_empty() {
                assert_eq!(frames, [WorthFrame::Revoked]);
                break;
            }
        }
        shutdown.request()?;
        // Keep the noisy socket open through shutdown. Already admitted
        // frames may finish, but input may not prolong the drain.
        loop {
            match source.read(&mut buf) {
                Ok(0) => break,
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => break,
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    })();
    if result.is_err() {
        shutdown.request()?;
    }
    worker.join().map_err(|_| "listener failed")??;
    result
}

#[test]
fn bounded_driver_wakes_for_an_earlier_insert_and_never_blocks_revocation() -> Test {
    use std::io::Read;
    use std::sync::{mpsc, Mutex};
    use worth_query_host::RawBytes;
    use worth_query_ops::{
        Dispatch, DriverOutcome, EffectDriver, EffectIntent, EffectPayload, Probe, ReconcileOutcome,
    };
    struct Blocked(mpsc::Sender<u64>, Mutex<mpsc::Receiver<()>>);
    impl EffectDriver for Blocked {
        fn dispatch(&self, send: &Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
            let _result = self.0.send(send.key().operation);
            if let Ok(wait) = self.1.lock()
                && wait.recv_timeout(Duration::from_secs(10)).is_ok()
            {
                DriverOutcome::Completed
            } else {
                DriverOutcome::Uncertain
            }
        }
        fn reconcile(&self, _: &Probe<'_>) -> ReconcileOutcome {
            ReconcileOutcome::StillUncertain
        }
    }
    let (fired, schedule) = mpsc::channel();
    let w = World::with_handler(move |_| {
        let _result = fired.send(());
        Ok(())
    })?;
    let (server, device) = (Keys::new()?, Keys::new()?);
    let s = w.server(&server, &device, b"reader")?;
    let key = s.verifying_key();
    let s = s.with_policy(NetPolicy {
        background_threads: std::num::NonZeroUsize::new(2).ok_or("threads")?,
        outstanding_jobs: std::num::NonZeroUsize::new(3).ok_or("capacity")?,
        ..NetPolicy::default()
    })?;
    let mut daemon = WorthNetDaemon::new(s)?;
    let (send, entered) = mpsc::channel();
    let (finish, wait) = mpsc::channel();
    daemon.set_effect_driver(Blocked(send, Mutex::new(wait)));
    let listener = mio::net::TcpListener::bind("127.0.0.1:0".parse()?)?;
    let addr = listener.local_addr()?;
    let stop = daemon.shutdown();
    let worker = std::thread::spawn(move || daemon.serve(listener));
    let result = (|| -> Test {
        let (mut client, mut socket) = network_peer(addr, &server, &device, key)?;
        w.home
            .session(w.author)?
            .act(Run::fresh(w.row, bank_program::Notify {}), |draft, _| {
                for operation in 1..=2 {
                    draft.send_effect(EffectIntent {
                        destination: 7,
                        operation,
                        payload: EffectPayload::Inline(RawBytes::from_array(&[1])),
                        max_sends: None,
                    })?;
                }
                Ok(())
            })?
            .executed()?;
        assert_eq!(entered.recv_timeout(Duration::from_secs(5))?, 1);
        // A second thread must fire the schedule while effect one is
        // blocked. Effect two must still await its predecessor.
        w.home
            .session(w.author)?
            .act(Run::fresh(w.author, Update {}), |draft, _| {
                draft
                    .schedule::<Update>(b"rates", Temporal::AtOrAfter(worth_query_host::Tick::ZERO))
            })?
            .executed()?;
        schedule.recv_timeout(Duration::from_secs(5))?;
        worth_query_ops::OpsHome::new(&w.home)
            .governance()
            .deactivate_principal(w.reader)?;
        let mut buf = [0; 2048];
        loop {
            let n = socket.read(&mut buf)?;
            if n == 0 {
                return Err("revocation lost".into());
            }
            let frames = client.step(buf.get(..n).ok_or("read overflow")?, &mut socket, now())?;
            if !frames.is_empty() {
                assert_eq!(frames, [WorthFrame::Revoked]);
                break;
            }
        }
        let pending = worth_query_ops::OpsHome::new(&w.home).due_effects(2)?;
        assert_eq!(pending.len(), 1);
        assert_eq!(pending.first().ok_or("pending")?.generation(), 0);
        assert!(entered.try_recv().is_err());
        Ok(())
    })();
    stop.request()?;
    let _result = finish.send(());
    worker.join().map_err(|_| "listener failed")??;
    result
}
