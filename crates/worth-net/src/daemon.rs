mod worker;
use crate::{ConnectionId, Error, WorthNetServer};
use mio::{
    net::{TcpListener, TcpStream},
    Events, Interest, Waker,
};
use std::{
    io::{self, Read},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
use worker::Worker;
use worth_http::WorthProgram;
use worth_query_host::{
    DueWork, EffectDriver, Error as HostError, ReclaimLimits, RefusalKind, MAIN,
};

const BACKOFF: i64 = 250_000;
type Reporter = Arc<dyn Fn(&HostError) + Send + Sync>;

const MAINTENANCE: i64 = 60_000_000;
#[derive(Clone)]
pub struct Shutdown {
    requested: Arc<AtomicBool>,
    wake: Arc<Waker>,
}
impl Shutdown {
    pub fn request(&self) -> Result<(), Error> {
        self.requested.store(true, Ordering::Release);
        self.wake.wake().map_err(|_| Error::Transport)
    }
}
pub struct WorthNetDaemon<P> {
    server: WorthNetServer<P>,
    shutdown: Shutdown,
    jobs: Option<Worker<i64>>,
    deadlines: Deadlines,
    draining: bool,
    _subscription: DueWork,
    dirty: Arc<AtomicBool>,
    driver: Option<Arc<dyn EffectDriver>>,
    effects: Option<Worker<(Arc<dyn EffectDriver>, i64, Reporter)>>,
    next: i64,
    report: Reporter,
    fatal: Option<Error>,
}
impl<P: WorthProgram> WorthNetDaemon<P> {
    pub fn new(server: WorthNetServer<P>) -> Result<Self, Error> {
        let maintenance = server.now()?.saturating_add(MAINTENANCE);
        let shutdown = Shutdown {
            requested: Arc::default(),
            wake: server.core.waker().clone(),
        };
        let (dirty, subscription) = subscribe(server.home(), shutdown.wake.clone())?;
        Ok(Self {
            server,
            shutdown,
            jobs: None,
            deadlines: Deadlines {
                maintenance,
                retry_at: i64::MIN,
                schedule_at: i64::MAX,
            },
            draining: false,
            _subscription: subscription,
            dirty,
            driver: None,
            effects: None,
            next: maintenance,
            report: Arc::new(report_error),
            fatal: None,
        })
    }
    pub fn shutdown(&self) -> Shutdown {
        self.shutdown.clone()
    }
    pub fn server(&mut self) -> &mut WorthNetServer<P> {
        &mut self.server
    }
    /// One worker admits one send or question only after its completion slot is free.
    pub fn set_effect_driver(&mut self, driver: impl EffectDriver + 'static) {
        self.driver = Some(Arc::new(driver));
        self.dirty.store(true, Ordering::Release);
    }
    pub fn on_error(&mut self, report: impl Fn(&HostError) + Send + Sync + 'static) {
        self.report = Arc::new(report);
    }
    fn work(&mut self, now: i64) -> Result<(), Error> {
        let changed = self.dirty.swap(false, Ordering::AcqRel);
        self.next = if let Some(jobs) = &mut self.jobs {
            jobs.pump(now, changed, now)?
        } else {
            // Manual owners explicitly drive their own schedule turn.
            self.deadlines
                .step(self.server.home(), now, changed, &self.report)?
        };
        if let Some(driver) = &self.driver {
            if self.effects.is_none() {
                let home = self.server.home().clone();
                self.effects = Some(Worker::new(
                    self.shutdown.clone(),
                    move |(driver, now, report): (Arc<dyn EffectDriver>, i64, Reporter)| {
                        let ledger = home.effects();
                        let result = ledger
                            .drive_effects(driver.as_ref(), 1)
                            .and_then(|_| ledger.next_due());
                        match result {
                            Ok(due) => Ok(due.map_or(i64::MAX, |t| t.unix_micros())),
                            Err(err) => retry(err, now, &report),
                        }
                    },
                )?);
            }
            if let Some(worker) = &mut self.effects {
                let at = worker.pump(now, changed, (driver.clone(), now, self.report.clone()))?;
                self.next = self.next.min(at);
            }
        }
        Ok(())
    }
    /// Process due home work once. True means all admitted peers have
    /// drained and close succeeded. A held home can be retried.
    pub fn pump(&mut self) -> Result<bool, Error> {
        if !self.shutdown.requested.load(Ordering::Acquire) {
            match self.server.now().and_then(|now| self.work(now)) {
                Ok(()) => return Ok(false),
                Err(err) => {
                    self.fatal = Some(err);
                    self.shutdown.request()?;
                }
            }
        }
        self.drain()
    }
    fn drain(&mut self) -> Result<bool, Error> {
        self.draining = true;
        self.server.drain();
        if self.fatal.is_some() {
            // A failed home can no longer validate disclosure. Release all
            // admitted sockets and subscriptions before attempting close.
            let peers: Vec<_> = self.server.core.entries().map(|(id, _)| id).collect();
            for id in peers {
                self.server.disconnect(id);
            }
        }
        if !self.server.core.is_empty() {
            return Ok(false);
        }
        // No active sockets remain. Bound the provider drain even if an
        // adapter ignores its timeout. Never admit another job on shutdown.
        let effects = self.effects.as_mut().map(Worker::drain).transpose();
        let jobs = self.jobs.as_mut().map(Worker::drain).transpose();
        let closed = self.server.home().close();
        if let Some(error) = self.fatal.take() {
            return Err(error);
        }
        effects?;
        jobs?;
        closed?;
        Ok(true)
    }
    fn timeout(&self) -> Result<Option<Duration>, Error> {
        let now = self.server.now()?;
        let peers = self.server.core.next_timeout(now, |c| c.deadline());
        // A running worker has no timer. Its completion wakes the poller.
        // Passing the sentinel as a duration overflows Darwin's poll timeout.
        if self.draining || self.next == i64::MAX {
            return Ok(peers);
        }
        let at = self.next;
        Ok(peers
            .into_iter()
            .chain([Duration::from_micros(
                u64::try_from(at.saturating_sub(now)).unwrap_or(0),
            )])
            .min())
    }
    pub fn serve(mut self, mut listener: TcpListener) -> Result<(), Error> {
        self.server.manage_transfers();
        let mut deadlines = self.deadlines;
        let home = self.server.home().clone();
        let report = self.report.clone();
        self.jobs = Some(Worker::new(self.shutdown.clone(), move |now| {
            deadlines.step(&home, now, true, &report)
        })?);
        self.server.core.listen(&mut listener)?;
        let mut listener = Some(listener);
        let mut events = Events::with_capacity(256);
        let mut scratch = [0; 1024];
        while !self.pump()? {
            if self.draining && listener.take().is_some() {
                self.server
                    .core
                    .waker()
                    .wake()
                    .map_err(|_| Error::Transport)?;
            }
            self.server.core.ready(&mut events, self.timeout()?)?;
            self.dispatch(&events, listener.as_ref(), &mut scratch)?;
        }
        Ok(())
    }
    fn dispatch(
        &mut self,
        events: &Events,
        listener: Option<&TcpListener>,
        scratch: &mut [u8],
    ) -> Result<(), Error> {
        let (accept, ready) = self
            .server
            .core
            .dispatch(events, self.server.now()?, |c| c.deadline());
        if accept
            && !self.shutdown.requested.load(Ordering::Acquire)
            && let Some(socket) = listener
        {
            self.server.accept(socket)?;
        }
        for (id, writable) in ready {
            if !self.draining && self.shutdown.requested.load(Ordering::Acquire) {
                break;
            }
            let mut io = self.server.core.take_socket(id)?;
            match self.service(id, &mut io, scratch, writable) {
                Ok(Some(interest)) if self.server.core.rearm(id, io, interest).is_ok() => continue,
                Err(Error::Host(error)) if error.is_fatal() => {
                    self.fatal = Some(Error::Host(error));
                    self.shutdown.request()?;
                    break;
                }
                Err(Error::Host(error)) if error.spec().kind != RefusalKind::Authz => {
                    (self.report)(&error)
                }
                Ok(_) | Err(_) => {}
            }
            self.server.disconnect(id);
        }
        Ok(())
    }
    fn service(
        &mut self,
        id: ConnectionId,
        io: &mut TcpStream,
        buffer: &mut [u8],
        writable: bool,
    ) -> Result<Option<Interest>, Error> {
        // One bounded read and one publication per turn. With 1024 bytes,
        // at most 48 encrypted records (including a partial) can complete.
        let mut count = 0;
        let mut again = false;
        if !self.draining && !self.shutdown.requested.load(Ordering::Acquire) {
            match io.read(buffer) {
                Ok(0) => return Ok(None),
                Ok(n) => {
                    count = n;
                    again = true;
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(e) if e.kind() == io::ErrorKind::Interrupted => again = true,
                Err(_) => return Ok(None),
            }
        }
        let p = self.server.step(
            id,
            buffer.get(..count).ok_or(Error::Transport)?,
            if writable { Some(io) } else { None },
        )?;
        if p.closed {
            return Ok(None);
        }
        // Edge-triggered readiness may never recur until WouldBlock.
        self.server.core.get_mut(id)?.read_again = again;
        Ok(Some(if p.wants_write {
            Interest::READABLE.add(Interest::WRITABLE)
        } else {
            Interest::READABLE
        }))
    }
}

fn report_error(error: &HostError) {
    use std::io::Write;
    let _result = writeln!(
        std::io::stderr(),
        "worth-net home work failed: {}",
        error.spec().code
    );
}

fn subscribe<P>(
    home: &worth_query_host::Home<P>,
    wake: Arc<Waker>,
) -> Result<(Arc<AtomicBool>, DueWork), Error> {
    let dirty = Arc::new(AtomicBool::new(true));
    let changed = dirty.clone();

    let subscription = home.on_due_work(move || {
        changed.store(true, Ordering::Release);
        drop(wake.wake());
    })?;
    Ok((dirty, subscription))
}

fn retry(err: HostError, now: i64, report: &Reporter) -> Result<i64, HostError> {
    if err.is_fatal() {
        return Err(err);
    }
    report(&err);
    Ok(if err.is_conflict() {
        now
    } else {
        now.saturating_add(BACKOFF)
    })
}
#[derive(Clone, Copy)]
struct Deadlines {
    maintenance: i64,
    retry_at: i64,
    schedule_at: i64,
}
impl Deadlines {
    fn step<P: WorthProgram>(
        &mut self,
        home: &worth_query_host::Home<P>,
        now: i64,
        changed: bool,
        report: &Reporter,
    ) -> Result<i64, HostError> {
        if now >= self.retry_at && (changed || now >= self.schedule_at) {
            let result = home.tick_schedules(MAIN).and_then(|_| home.next_wake(MAIN));
            self.schedule_at = match result {
                Ok(at) => {
                    self.retry_at = i64::MIN;
                    at.and_then(|t| i64::try_from(t.get()).ok())
                        .unwrap_or(i64::MAX)
                }
                Err(error) => {
                    self.retry_at = retry(error, now, report)?;
                    self.retry_at
                }
            };
        }
        if now >= self.maintenance {
            self.maintenance = match home
                .storage()
                .maintain(ReclaimLimits::new(64, 4 * 1024 * 1024))
            {
                Ok(_) => now.saturating_add(MAINTENANCE),
                Err(err) => retry(err, now, report)?,
            };
        }
        Ok(self.schedule_at.min(self.maintenance))
    }
}
