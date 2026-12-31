use super::bank::*;
use bank_program::{BoundedString, Notify, RatesHook, ScheduleRates};
use std::{
    sync::{atomic::Ordering, mpsc, Arc},
    time::Duration,
};
use worth_net::*;
use worth_query_host::{Run, MAIN};
use worth_query_ops::{
    Dispatch, DriverOutcome, EffectDriver, EffectIntent, IdempotencyKey, Probe, ReconcileOutcome,
};

fn schedule(w: &World, name: &str, at: u64) -> Test {
    w.home
        .session(w.author)?
        .act(Run::fresh(ScheduleRates {
            name: BoundedString::new(name)?,
            at_tick: None,
            interval_micros: Some(at),
            catch_up_all: true,
        }))?
        .executed()?;
    Ok(())
}

#[test]
fn earlier_schedule_wakes_listener_without_network_activity() -> Test {
    let (tx, rx) = mpsc::channel();
    let hook = RatesHook::default();
    *hook.notify.lock().map_err(|_| "lock")? = Some(tx);
    let w = World::with_hook(hook)?;
    schedule(&w, "late", 60_000_000)?;
    let mut daemon = WorthNetDaemon::new(w.server(&Keys::new()?, &Keys::new()?, b"reader")?)?;
    assert!(!daemon.pump()?);
    let clock = w.clock.clone();
    let home = w.home.clone();
    let advance = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let _subscription = worth_query_ops::OpsHome::new(&w.home).home_work(move || {
        if advance.swap(false, Ordering::AcqRel) {
            let _result = worth_query_ops::OpsHome::new(&home).tick_schedules(MAIN);
            let _result = clock.advance(Duration::from_secs(1));
        }
    })?;
    let listener = mio::net::TcpListener::bind("127.0.0.1:0".parse()?)?;
    let stop = daemon.shutdown();
    // Wait for the listener to finish a full accept/read turn before
    // publishing the earlier deadline. No peer remains to wake it.
    let mut ready = std::net::TcpStream::connect(listener.local_addr()?)?;
    ready.set_read_timeout(Some(Duration::from_secs(5)))?;
    ready.shutdown(std::net::Shutdown::Write)?;
    let worker = std::thread::spawn(move || daemon.serve(listener));
    assert_eq!(std::io::Read::read(&mut ready, &mut [0])?, 0);
    schedule(&w, "early", 1_000_000)?;
    // The daemon can contend with the subscription's tick and start its
    // backoff after the clock advances. Keep the five-second wait bounded.
    let step = Duration::from_millis(250);
    let mut fired = rx.recv_timeout(step);
    for _ in 1..20 {
        if fired != Err(mpsc::RecvTimeoutError::Timeout) {
            break;
        }
        let _result = w.clock.advance(step);
        fired = rx.recv_timeout(step);
    }
    stop.request()?;
    worker.join().map_err(|_| "daemon stopped")??;
    fired?;
    Ok(())
}

#[test]
fn schedule_conflict_and_handler_failure_back_off_without_losing_subscriber() -> Test {
    let (read_ready, read_wait) = mpsc::channel();
    let (written, changed) = mpsc::channel();
    let hook = RatesHook::default();
    let count = hook.calls.clone();
    *hook.fail_on_call.lock().map_err(|_| "lock")? = Some(1);
    let w = World::with_hook(hook.clone())?;
    *hook.pause_on_call.lock().map_err(|_| "lock")? = Some((0, w.row, read_ready, changed));
    let (server, client) = (Keys::new()?, Keys::new()?);
    let mut d = WorthNetDaemon::new(w.server(&server, &client, b"reader")?)?;
    let (tx, rx) = mpsc::channel();
    d.on_error(move |e| {
        let _result = tx.send(e.is_conflict());
    });
    let (id, mut c, _) = open(d.server(), &server, &client, None)?;
    schedule(&w, "due", 1_000_000)?;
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
    assert_eq!(rx.try_iter().collect::<Vec<_>>(), [true]);
    assert_eq!(count.load(Ordering::SeqCst), 1);
    w.clock.advance(Duration::from_millis(250))?;
    assert!(!d.pump()?);
    assert_eq!(rx.try_iter().collect::<Vec<_>>(), [false]);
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
    assert!(worth_query_ops::OpsHome::new(&w.home)
        .next_wake(MAIN)?
        .is_some_and(|t| t.get() > 1_250_100));
    Ok(())
}

struct Provider(mpsc::Sender<(bool, IdempotencyKey)>);
impl EffectDriver for Provider {
    fn dispatch(&self, send: &Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        let _result = self.0.send((false, *send.key()));
        DriverOutcome::Uncertain
    }
    fn reconcile(&self, probe: &Probe<'_>) -> ReconcileOutcome {
        let _result = self.0.send((true, *probe.key()));
        ReconcileOutcome::Confirmed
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
    for sequence in 0..17u64 {
        session
            .act(Run::fresh(Notify {
                account: w.row,
                alert_one: Some(sequence),
                alert_two: None,
            }))?
            .executed()?;
    }
    let ledger = &w.home;
    assert!(worth_query_ops::OpsHome::new(ledger)
        .due_effects(0)?
        .is_empty());
    assert_eq!(
        worth_query_ops::OpsHome::new(ledger).due_effects(2)?.len(),
        2
    );
    let receive = |d: &mut WorthNetDaemon<bank_program::Bank>| -> Test<_> {
        let mut observed = Vec::new();
        for _ in 0..64 {
            assert!(!d.pump()?);
            observed.extend(rx.try_iter());
            if observed.len() == 17 {
                return Ok(observed);
            }
            assert!(d.server().wait(Some(Duration::from_secs(5)))?);
        }
        Err("worker did not finish".into())
    };
    let sent = receive(&mut d)?;
    assert!(sent.iter().all(|(reconcile, _)| !*reconcile));
    assert!(worth_query_ops::OpsHome::new(ledger)
        .due_effects(1)?
        .is_empty());
    // Wait for settlement before advancing the authority clock.
    for _ in 0..8 {
        if worth_query_ops::OpsHome::new(&w.home)
            .census()?
            .in_flight_effects
            == 0
        {
            break;
        }
        assert!(d.server().wait(Some(Duration::from_secs(5)))?);
    }
    w.clock.advance(Duration::from_secs(1))?;
    let observed = receive(&mut d)?;
    assert!(observed.iter().all(|(reconcile, _)| *reconcile));
    let mut dispatched: Vec<_> = sent.into_iter().map(|(_, key)| key).collect();
    let mut asked: Vec<_> = observed.into_iter().map(|(_, key)| key).collect();
    dispatched.sort();
    asked.sort();
    assert_eq!(dispatched, asked);
    Ok(())
}

struct Broken;
impl EffectDriver for Broken {
    fn dispatch(&self, _: &Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        std::panic::resume_unwind(Box::new("broken driver"))
    }
    fn reconcile(&self, _: &Probe<'_>) -> ReconcileOutcome {
        ReconcileOutcome::Confirmed
    }
}

#[test]
fn a_driver_that_panics_stops_the_daemon_instead_of_losing_its_send() -> Test {
    let w = World::new()?;
    let mut d = WorthNetDaemon::new(w.server(&Keys::new()?, &Keys::new()?, b"reader")?)?;
    d.set_effect_driver(Broken);
    assert!(!d.pump()?);
    w.home
        .session(w.author)?
        .act(Run::fresh(Notify {
            account: w.row,
            alert_one: Some(0),
            alert_two: None,
        }))?
        .executed()?;
    for _ in 0..8 {
        match d.pump() {
            Ok(stopped) => assert!(!stopped),
            Err(e) => {
                assert!(matches!(e, Error::Transport), "{e:?}");
                assert!(matches!(d.server().connect(), Err(Error::Draining)));
                return Ok(());
            }
        }
        d.server().wait(Some(Duration::from_secs(5)))?;
    }
    Err("the daemon ignored the panic".into())
}

#[test]
fn an_unattended_interval_catches_up_once_when_the_daemon_restarts() -> Test {
    let hook = RatesHook::default();
    let entries = hook.calls.clone();
    let w = World::with_hook(hook)?;
    let (server, device) = (Keys::new()?, Keys::new()?);
    schedule(&w, "offline", 1_000_000)?;
    let mut first = WorthNetDaemon::new(w.server(&server, &device, b"reader")?)?;
    assert!(!first.pump()?);
    drop(first);
    w.clock.advance(Duration::from_secs(3))?;
    let mut resumed = WorthNetDaemon::new(w.server(&server, &device, b"reader")?)?;
    assert!(!resumed.pump()?);
    assert_eq!(entries.load(Ordering::SeqCst), 3);
    assert!(!resumed.pump()?);
    assert_eq!(entries.load(Ordering::SeqCst), 3);
    Ok(())
}

#[test]
fn an_activation_callback_can_retry_without_waiting_on_its_own_tick() -> Test {
    let w = World::new()?;
    schedule(&w, "activate", 1_000_000)?;
    let home = w.home.clone();
    let (tx, rx) = mpsc::channel();
    let _work = worth_query_ops::OpsHome::new(&w.home).home_work(move || {
        let _sent = tx.send(
            worth_query_ops::OpsHome::new(&home)
                .tick_schedules(MAIN)
                .is_err_and(|e| e.is_conflict()),
        );
    })?;
    worth_query_ops::OpsHome::new(&w.home).tick_schedules(MAIN)?;
    assert!(rx.try_recv()?);
    Ok(())
}

#[test]
fn a_publication_cannot_shorten_backoff_after_a_timer_fires() -> Test {
    let hook = RatesHook::default();
    let count = hook.calls.clone();
    *hook.fail_on_call.lock().map_err(|_| "lock")? = Some(0);
    let w = World::with_hook(hook)?;
    schedule(&w, "timer", 1_000_000)?;
    let mut d = WorthNetDaemon::new(w.server(&Keys::new()?, &Keys::new()?, b"reader")?)?;
    assert!(!d.pump()?);
    assert!(!d.pump()?);
    w.clock.advance(Duration::from_secs(1))?;
    assert!(!d.pump()?);
    assert_eq!(count.load(Ordering::SeqCst), 1);
    w.balance(74)?;
    w.clock.advance(Duration::from_micros(249_999))?;
    assert!(!d.pump()?);
    assert_eq!(count.load(Ordering::SeqCst), 1);
    w.clock.advance(Duration::from_micros(1))?;
    assert!(!d.pump()?);
    assert_eq!(count.load(Ordering::SeqCst), 2);
    Ok(())
}

#[test]
fn a_home_that_closed_while_parked_stops_the_daemon_on_its_next_turn() -> Test {
    let w = World::new()?;
    let mut d = WorthNetDaemon::new(w.server(&Keys::new()?, &Keys::new()?, b"reader")?)?;
    assert!(!d.pump()?);
    w.home.close()?;
    assert!(matches!(d.pump(), Err(Error::Host(error)) if error.is_fatal()));
    assert!(matches!(d.server().connect(), Err(Error::Draining)));
    Ok(())
}
