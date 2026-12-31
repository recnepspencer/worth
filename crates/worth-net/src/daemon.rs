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
use worth_http::{Worker, WorthProgram};
use worth_query_host::{Error as HostError, RefusalKind};
use worth_query_ops::{EffectDriver, HomeTask, HomeWork, IssuedWork, OpsHome};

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
pub struct WorthNetDaemon<P: worth_query_decl::lowering::ProgramScope> {
    server: WorthNetServer<P>,
    shutdown: Shutdown,
    executor: Option<Worker<IssuedWork, Result<(), HostError>>>,
    graph: HomeWork<P>,
    serving: bool,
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
        let graph = OpsHome::new(server.home()).home_work(move || drop(wake.wake()))?;
        Ok(Self {
            server,
            shutdown,
            executor: None,
            graph,
            serving: false,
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
    /// HomeWork issues one effect at a time, independently of schedules and maintenance.
    pub fn set_effect_driver(&mut self, driver: impl EffectDriver + 'static) {
        self.driver = Some(Arc::new(driver));
        self.graph.invalidate();
    }
    pub fn on_error(&mut self, report: impl Fn(&HostError) + Send + Sync + 'static) {
        self.report = Arc::new(report);
    }
    fn work(&mut self) -> Result<(), Error> {
        if let Some(executor) = &mut self.executor {
            while let Some((job, result)) = executor.completed()? {
                let result = result.ok_or(Error::Transport)?;
                self.graph.complete(job, result, self.report.as_ref())?;
            }
        }
        let jobs = self
            .graph
            .advance(self.driver.clone(), self.report.as_ref())?;
        for (job, operation) in jobs {
            if self.shutdown.requested.load(Ordering::Acquire) {
                break;
            }
            if self.serving || job.task() == HomeTask::Effect {
                let shutdown = self.shutdown.clone();
                let executor = match &mut self.executor {
                    Some(executor) => executor,
                    None => self.executor.insert(Worker::new(
                        "worth-net-home",
                        self.server.policy().background_threads,
                        self.server.policy().outstanding_jobs,
                        &shutdown.wake,
                        ends_home_work,
                    )?),
                };
                executor.submit(job, move || {
                    if shutdown.requested.load(Ordering::Acquire) {
                        return Ok(());
                    }
                    operation()
                })?;
            } else {
                // Manual callers finish the timer turn before returning.
                self.graph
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
        let jobs = self.finish_work();
        let closed = self.server.home().close();
        if let Some(error) = self.fatal.take() {
            return Err(error);
        }
        jobs?;
        closed?;
        Ok(true)
    }
    fn finish_work(&mut self) -> Result<(), Error> {
        let Some(executor) = &mut self.executor else {
            return Ok(());
        };
        // One failed turn may have a sibling still using the home.
        let mut outcome = Ok(());
        loop {
            match executor.drain(self.server.policy().drain_timeout) {
                Ok(Some((_, result))) => {
                    if outcome.is_ok() {
                        outcome = result
                            .ok_or(Error::Transport)
                            .and_then(|r| r.map_err(Error::Host));
                    }
                }
                Ok(None) => return outcome,
                Err(error) => return outcome.and(Err(error.into())),
            }
        }
    }
    fn timeout(&self) -> Result<Option<Duration>, Error> {
        let now = self.server.now()?;
        let peers = self.server.core.next_timeout(now, |c| c.deadline());
        let work = (!self.draining).then(|| self.graph.wake_in(now)).flatten();
        Ok(peers.into_iter().chain(work).min())
    }
    pub fn serve(mut self, mut listener: TcpListener) -> Result<(), Error> {
        self.serving = true;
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

/// Work queued behind a panic or a fatal error must not touch the home.
fn ends_home_work(result: &Option<Result<(), HostError>>) -> bool {
    result
        .as_ref()
        .is_none_or(|result| result.as_ref().is_err_and(HostError::is_fatal))
}

fn report_error(error: &HostError) {
    use std::io::Write;
    let _result = writeln!(std::io::stderr(), "worth-net home work failed: {error}");
}
