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
use worth_http::WorthProgram;
use worth_query_host::{DueWork, EffectDriver, Error as HostError, ReclaimLimits, MAIN};

const BACKOFF: i64 = 250_000;
const EFFECT_BATCH: usize = 16;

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
    maintenance: i64,
    draining: bool,
    _subscription: DueWork,
    dirty: Arc<AtomicBool>,
    driver: Option<Box<dyn EffectDriver + Send>>,
    scan: u64,
    effects_at: i64,
    retry_at: i64,
    schedule_at: i64,
    next: i64,
    report: Box<dyn Fn(&HostError) + Send>,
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
            maintenance,
            draining: false,
            _subscription: subscription,
            dirty,
            driver: None,
            scan: 0,
            effects_at: 0,
            retry_at: i64::MIN,
            schedule_at: i64::MAX,
            next: maintenance,
            report: Box::new(report_error),
            fatal: None,
        })
    }
    pub fn shutdown(&self) -> Shutdown {
        self.shutdown.clone()
    }
    pub fn server(&mut self) -> &mut WorthNetServer<P> {
        &mut self.server
    }
    /// Each turn visits at most 16 ledger rows, including reconciliations.
    pub fn set_effect_driver(&mut self, driver: impl EffectDriver + Send + 'static) {
        self.driver = Some(Box::new(driver));
        self.dirty.store(true, Ordering::Release);
    }
    pub fn on_error(&mut self, report: impl Fn(&HostError) + Send + 'static) {
        self.report = Box::new(report);
    }
    fn schedules(&self) -> Result<i64, HostError> {
        let home = self.server.home();
        // A newly published interval needs a tick to persist its activation
        // before next_wake can supply a stable deadline.
        home.tick_schedules(MAIN)?;
        Ok(home
            .next_wake(MAIN)?
            .and_then(|t| i64::try_from(t.get()).ok())
            .unwrap_or(i64::MAX))
    }
    fn retry(&mut self, err: HostError, now: i64) -> Result<i64, Error> {
        if err.is_fatal() {
            return Err(err.into());
        }
        (self.report)(&err);
        Ok(if err.is_conflict() {
            now
        } else {
            now.saturating_add(BACKOFF)
        })
    }
    fn work(&mut self, now: i64) -> Result<(), Error> {
        let changed = self.dirty.swap(false, Ordering::AcqRel);
        if now >= self.retry_at && (changed || now >= self.schedule_at) {
            self.schedule_at = match self.schedules() {
                Ok(at) => {
                    self.retry_at = i64::MIN;
                    at
                }
                Err(error) => {
                    self.retry_at = self.retry(error, now)?;
                    self.retry_at
                }
            };
        }
        self.next = self.schedule_at;
        if let Some(driver) = self.driver.as_deref() {
            if changed {
                self.effects_at = now;
            }
            if now >= self.effects_at {
                match self
                    .server
                    .home()
                    .effects()
                    .drive(driver, self.scan, EFFECT_BATCH)
                {
                    Ok(Some(next)) => {
                        self.scan = next;
                        self.effects_at = now;
                    }
                    Ok(None) => {
                        self.scan = 0;
                        self.effects_at = now.saturating_add(1_000_000);
                    }
                    Err(error) => self.effects_at = self.retry(error, now)?,
                }
            }
            self.next = self.next.min(self.effects_at);
        }
        if now >= self.maintenance {
            self.maintenance = match self
                .server
                .home()
                .storage()
                .reclaim_within_budget(ReclaimLimits::new(64, 4 * 1024 * 1024))
            {
                Ok(_) => now.saturating_add(MAINTENANCE),
                Err(err) => self.retry(err, now)?,
            };
        }
        self.next = self.next.min(self.maintenance);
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
        let closed = self.server.home().close();
        if let Some(error) = self.fatal.take() {
            return Err(error);
        }
        closed?;
        Ok(true)
    }
    fn timeout(&self) -> Result<Option<Duration>, Error> {
        let now = self.server.now()?;
        let peers = self.server.core.next_timeout(now, |c| c.deadline());
        if self.draining {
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
            if let Ok(Some(interest)) = self.service(id, &mut io, scratch, writable)
                && self.server.core.rearm(id, io, interest).is_ok()
            {
                continue;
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
    let _result = writeln!(std::io::stderr(), "worth-net home work failed: {error}");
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
