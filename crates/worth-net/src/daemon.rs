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
    EffectDriver, Error as HostError, Home, HomeTask, HomeWork, IssuedWork, ReclaimLimits,
    RefusalKind, Timestamp, MAIN,
};

type Operation = Box<dyn FnOnce() -> Result<(), HostError> + Send>;
type Reporter = Arc<dyn Fn(&HostError) + Send + Sync>;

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
    executor: Option<Worker>,
    deadlines: Deadlines,
    draining: bool,
    driver: Option<Arc<dyn EffectDriver>>,
    report: Reporter,
    fatal: Option<Error>,
}
impl<P: WorthProgram> WorthNetDaemon<P> {
    pub fn new(server: WorthNetServer<P>) -> Result<Self, Error> {
        let shutdown = Shutdown {
            requested: Arc::default(),
            wake: server.core.waker().clone(),
        };
        let wake = shutdown.wake.clone();
        let graph = server.home().home_work(move || drop(wake.wake()))?;
        Ok(Self {
            server,
            shutdown,
            executor: None,
            deadlines: Deadlines {
                graph,
                serving: false,
            },
            draining: false,
            driver: None,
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
        self.deadlines.graph.invalidate();
    }
    pub fn on_error(&mut self, report: impl Fn(&HostError) + Send + Sync + 'static) {
        self.report = Arc::new(report);
    }
    fn work(&mut self) -> Result<(), Error> {
        if let Some(executor) = &mut self.executor {
            for (job, result) in executor.completed()? {
                self.deadlines
                    .graph
                    .complete(job, result, self.report.as_ref())?;
            }
        }
        let home = self.server.home();
        let driver = self.driver.clone();
        let jobs = self.deadlines.step(
            home,
            self.report.as_ref(),
            || {
                driver
                    .as_ref()
                    .map(|_| home.effects().next_due())
                    .transpose()
                    .map(Option::flatten)
            },
            |home| {
                let driver = driver.clone();
                Box::new(move || {
                    home.effects()
                        .drive_effects(driver.as_deref().ok_or(HostError::LiveClosed)?, 1)
                        .map(drop)
                })
            },
        )?;
        for (job, operation) in jobs {
            if self.shutdown.requested.load(Ordering::Acquire) {
                break;
            }
            if self.deadlines.serving || job.task() == HomeTask::Effect {
                if self.executor.is_none() {
                    self.executor = Some(Worker::new(self.shutdown.clone())?);
                }
                self.executor
                    .as_mut()
                    .ok_or(Error::Transport)?
                    .submit(job, operation)?;
            } else {
                // Manual callers finish the timer turn before returning.
                self.deadlines
                    .graph
                    .complete(job, operation(), self.report.as_ref())?;
            }
        }
        Ok(())
    }
    /// Process due home work once. True means all admitted peers have
    /// drained and close succeeded. A held home can be retried.
    pub fn pump(&mut self) -> Result<bool, Error> {
        if !self.shutdown.requested.load(Ordering::Acquire) {
            match self.work() {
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
        let jobs = self.executor.as_mut().map(Worker::drain).transpose();
        let closed = self.server.home().close();
        if let Some(error) = self.fatal.take() {
            return Err(error);
        }
        jobs?;
        closed?;
        Ok(true)
    }
    fn timeout(&self) -> Result<Option<Duration>, Error> {
        let now = self.server.now()?;
        let peers = self.server.core.next_timeout(now, |c| c.deadline());
        let Some(at) = self
            .deadlines
            .graph
            .next_wake()
            .filter(|_| !self.draining)
            .and_then(|at| i64::try_from(at.get()).ok())
        else {
            return Ok(peers);
        };
        Ok(peers
            .into_iter()
            .chain([Duration::from_micros(
                u64::try_from(at.saturating_sub(now)).unwrap_or(0),
            )])
            .min())
    }
    pub fn serve(mut self, mut listener: TcpListener) -> Result<(), Error> {
        self.deadlines.serving = true;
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
    let _result = writeln!(std::io::stderr(), "worth-net home work failed: {error}");
}

/// Bind graph starts to the I/O available at this edge. No timer,
/// retries or durable claims are kept here.
struct Deadlines {
    graph: HomeWork,
    serving: bool,
}

impl Deadlines {
    fn step<P: WorthProgram>(
        &mut self,
        home: &Home<P>,
        on_error: &dyn Fn(&HostError),
        effects: impl FnOnce() -> Result<Option<Timestamp>, HostError>,
        dispatch: impl Fn(Home<P>) -> Operation,
    ) -> Result<Vec<(IssuedWork, Operation)>, HostError> {
        let ready = self
            .graph
            .advance(|| home.next_wake(MAIN), effects, on_error)?;
        Ok(ready
            .into_iter()
            .map(|job| {
                let home = home.clone();
                let run: Operation = match job.task() {
                    HomeTask::Schedules => Box::new(move || home.tick_schedules(MAIN).map(drop)),
                    HomeTask::Maintenance => Box::new(move || {
                        home.storage()
                            .reclaim_within_budget(ReclaimLimits::new(64, 4 * 1024 * 1024))
                            .map(drop)
                    }),
                    HomeTask::Effect => dispatch(home),
                };
                (job, run)
            })
            .collect())
    }
}
