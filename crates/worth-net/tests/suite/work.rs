use super::bank::*;
use bank_program::{Notify, Update};
use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc, Arc,
    },
    time::Duration,
};
use worth_net::*;
use worth_query_host::{
    DriverOutcome, EffectDriver, EffectIntent, EffectPayload, Error as HostError, IdempotencyKey,
    InlineBytes, MissedTicks, Run, Temporal, TickSpan, MAIN,
};

fn schedule(w: &World, name: &[u8], at: u64) -> Test {
    w.home
        .session(w.author)?
        .act::<Update, _>(Run::Fresh, w.author, None, |d| {
            d.schedule::<Update>(
                name,
                Temporal::Interval {
                    period: TickSpan::new(at).unwrap_or(TickSpan::ONE),
                    missed: MissedTicks::CatchUpAll,
                },
            )
        })?
        .executed()?;
    Ok(())
}

#[test]
fn earlier_schedule_wakes_listener_without_network_activity() -> Test {
    let (tx, rx) = mpsc::channel();
    let w = World::with_handler(move |_| {
        let _result = tx.send(());
        Ok(())
    })?;
    schedule(&w, b"late", 60_000_000)?;
    let clock = w.clock.clone();
    let home = w.home.clone();
    let advance = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let _subscription = w.home.on_due_work(move || {
        if advance.swap(false, Ordering::AcqRel) {
            let _result = home.tick_schedules(MAIN);
            let _result = clock.advance(Duration::from_secs(1));
        }
    })?;
    let mut daemon = WorthNetDaemon::new(w.server(&Keys::new()?, &Keys::new()?, b"reader")?)?;
    assert!(!daemon.pump()?);
    let listener = mio::net::TcpListener::bind("127.0.0.1:0".parse()?)?;
    let stop = daemon.shutdown();
    // Wait for the listener to finish a full accept/read turn before
    // publishing the earlier deadline. No peer remains to wake it.
    let mut ready = std::net::TcpStream::connect(listener.local_addr()?)?;
    ready.set_read_timeout(Some(Duration::from_secs(5)))?;
    ready.shutdown(std::net::Shutdown::Write)?;
    let worker = std::thread::spawn(move || daemon.serve(listener));
    assert_eq!(std::io::Read::read(&mut ready, &mut [0])?, 0);
    schedule(&w, b"early", 1_000_000)?;
    let fired = rx.recv_timeout(Duration::from_secs(5));
    stop.request()?;
    worker.join().map_err(|_| "daemon stopped")??;
    fired?;
    Ok(())
}

#[test]
fn contention_retries_next_turn_and_handler_failure_backs_off_without_losing_subscriber() -> Test {
    let count = Arc::new(AtomicUsize::new(0));
    let called = count.clone();
    let target = Arc::new(std::sync::OnceLock::new());
    let row = target.clone();
    let (read_ready, read_wait) = mpsc::channel();
    let (written, changed) = mpsc::channel();
    let changed = std::sync::Mutex::new(changed);
    let w = World::with_handler(move |draft| match called.fetch_add(1, Ordering::SeqCst) {
        0 => {
            let row = *row.get().ok_or(HostError::LiveClosed)?;
            let _snapshot = draft.field(row, bank_program::Account::BALANCE)?;
            read_ready.send(()).map_err(|_| HostError::LiveClosed)?;
            changed
                .lock()
                .map_err(|_| HostError::LiveClosed)?
                .recv_timeout(Duration::from_secs(5))
                .map_err(|_| HostError::LiveClosed)?;
            Ok(())
        }
        1 => Err(HostError::Undeclared {
            name: "test handler",
        }),
        _ => Ok(()),
    })?;
    target.set(w.row).map_err(|_| "duplicate target")?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let mut d = WorthNetDaemon::new(w.server(&server, &client, b"reader")?)?;
    let (tx, rx) = mpsc::channel();
    d.on_error(move |e| {
        let _result = tx.send(e.is_conflict());
    });
    let (id, mut c, _) = open(d.server(), &server, &client, None)?;
    schedule(&w, b"due", 1_000_000)?;
    assert!(!d.pump()?);
    w.clock.advance(Duration::from_secs(1))?;
    std::thread::scope(|scope| -> Test {
        let w = &w;
        let writer = scope.spawn(move || {
            if read_wait.recv_timeout(Duration::from_secs(5)).is_ok() && w.balance(60).is_ok() {
                written.send(()).is_ok()
            } else {
                false
            }
        });
        assert!(!d.pump()?);
        assert!(writer.join().map_err(|_| "writer failed")?);
        Ok(())
    })?;
    for _ in 0..3 {
        assert!(!d.pump()?);
    }
    assert_eq!(rx.try_iter().collect::<Vec<_>>(), [true, false]);
    assert_eq!(count.load(Ordering::SeqCst), 2);
    c.credit(LIVE, 1)?;
    send(&mut c, d.server(), id)?;
    // The winning transaction changed the visible balance to 60.
    assert!(matches!(
        read(&mut c, d.server(), id)?,
        WorthFrame::Delta { .. }
    ));
    w.clock.advance(Duration::from_millis(250))?;
    assert!(!d.pump()?);
    assert_eq!(count.load(Ordering::SeqCst), 3);
    assert!(w.home.next_wake(MAIN)?.is_some_and(|t| t.get() > 1_250_100));
    Ok(())
}

struct Provider(mpsc::Sender<(bool, IdempotencyKey)>);
impl EffectDriver for Provider {
    fn dispatch(&self, key: &IdempotencyKey, _: &EffectIntent) -> DriverOutcome {
        let _result = self.0.send((false, *key));
        DriverOutcome::Uncertain
    }
    fn reconcile(&self, key: &IdempotencyKey) -> DriverOutcome {
        let _result = self.0.send((true, *key));
        DriverOutcome::Completed
    }
}
#[test]
fn bounded_driver_settles_and_reconciles_by_key_without_resending() -> Test {
    let w = World::new()?;
    let mut d = WorthNetDaemon::new(w.server(&Keys::new()?, &Keys::new()?, b"reader")?)?;
    let (tx, rx) = mpsc::channel();
    d.set_effect_driver(Provider(tx));
    assert!(!d.pump()?);
    let session = w.home.session(w.author)?;
    for operation in 0..17 {
        let intent = EffectIntent {
            destination: 7,
            operation,
            payload: EffectPayload::Inline(InlineBytes::try_new(vec![1])?),
        };
        session
            .act::<Notify, _>(Run::Fresh, w.row.id(), None, |draft| {
                draft.send_effect(intent.clone())
            })?
            .executed()?;
    }
    let ledger = w.home.effects();
    assert!(ledger.due_effects(0)?.is_empty());
    assert_eq!(ledger.due_effects(2)?.len(), 2);
    assert!(d.server().wait(Some(Duration::ZERO))?);
    assert!(!d.pump()?);
    assert_eq!(ledger.due_effects(20)?.len(), 1);
    assert!(!d.pump()?);
    let sent = rx.try_iter().collect::<Vec<_>>();
    assert_eq!(sent.len(), 17);
    assert!(sent.iter().all(|(reconcile, _)| !*reconcile));
    assert!(ledger.due_effects(1)?.is_empty());
    w.clock.advance(Duration::from_secs(1))?;
    for _ in 0..2 {
        assert!(!d.pump()?);
    }
    let observed = rx.try_iter().collect::<Vec<_>>();
    assert_eq!(
        observed,
        sent.into_iter()
            .map(|(_, key)| (true, key))
            .collect::<Vec<_>>()
    );
    assert_eq!(w.home.census()?.in_flight_effects, 0);
    Ok(())
}
