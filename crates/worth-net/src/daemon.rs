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
use worth_query_host::{ReclaimLimits, MAIN};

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
}
impl<P: WorthProgram> WorthNetDaemon<P> {
    pub fn new(server: WorthNetServer<P>) -> Result<Self, Error> {
        let maintenance = server.now()?.saturating_add(MAINTENANCE);
        let shutdown = Shutdown {
            requested: Arc::default(),
            wake: server.core.waker().clone(),
        };
        Ok(Self {
            server,
            shutdown,
            maintenance,
            draining: false,
        })
    }
    pub fn shutdown(&self) -> Shutdown {
        self.shutdown.clone()
    }
    pub fn server(&mut self) -> &mut WorthNetServer<P> {
        &mut self.server
    }
    /// Process due home work once. True means all admitted peers have
    /// drained and close succeeded. A held home can be retried.
    pub fn pump(&mut self) -> Result<bool, Error> {
        if self.shutdown.requested.load(Ordering::Acquire) {
            self.draining = true;
            self.server.drain();
            if self.server.core.is_empty() {
                self.server.home().close()?;
                return Ok(true);
            }
            return Ok(false);
        }
        let now = self.server.now()?;
        let home = self.server.home();
        if home
            .next_wake(MAIN)?
            .is_some_and(|t| t.get() <= u64::try_from(now).unwrap_or(0))
        {
            home.tick_schedules(MAIN)?;
        }
        if now >= self.maintenance {
            home.storage()
                .reclaim_within_budget(ReclaimLimits::new(64, 4 * 1024 * 1024))?;
            self.maintenance = now.saturating_add(MAINTENANCE);
        }
        Ok(false)
    }
    fn timeout(&self) -> Result<Option<Duration>, Error> {
        let now = self.server.now()?;
        let peers = self.server.core.next_timeout(now, |c| c.deadline());
        if self.draining {
            return Ok(peers);
        }
        let at = self
            .server
            .home()
            .next_wake(MAIN)?
            .map_or(self.maintenance, |t| {
                self.maintenance
                    .min(i64::try_from(t.get()).unwrap_or(i64::MAX))
            });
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
        let mut scratch = [0; 16384];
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
        let mut p = self.server.step(id, &[], None)?;
        while !p.closed && !self.draining {
            match io.read(buffer) {
                Ok(0) => return Ok(None),
                Ok(n) => {
                    p = self
                        .server
                        .step(id, buffer.get(..n).ok_or(Error::Transport)?, None)?
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Ok(None),
            }
        }
        if writable && !p.closed && p.wants_write {
            p = self.server.step(id, &[], Some(io))?;
        }
        if p.closed {
            return Ok(None);
        }
        Ok(Some(if p.wants_write {
            Interest::READABLE.add(Interest::WRITABLE)
        } else {
            Interest::READABLE
        }))
    }
}
