//! The same absolute budget covers the handshake, framing and flush.
//! Progress on a partial TLS record never restarts that budget.
use super::{serve, Error, Peer, ServerConfig, TcpStream, VoterPort, TIMEOUT};
use std::{
    io::{self, Read, Write},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
use worth_query_host::{Clock, SystemClock};

pub(super) struct Deadline {
    stream: TcpStream,
    start: SystemClock,
    budget: Duration,
    stop: Option<Arc<AtomicBool>>,
}
impl Deadline {
    pub fn new(stream: TcpStream, start: SystemClock) -> Result<Self, Error> {
        stream.set_nodelay(true).map_err(|_| Error::Transport)?;
        Ok(Self {
            stream,
            start,
            budget: TIMEOUT,
            stop: None,
        })
    }
    // Only after a full authenticated request. A higher-term vote can
    // need two local manifest replacements and two witness flushes.
    // The absolute deadline still runs from accept/connect, and stays
    // inside the ten-second authority reservation.
    pub fn awaiting_durability(&mut self) {
        self.budget = Duration::from_secs(6);
    }
    fn remaining(&self) -> io::Result<Duration> {
        if self
            .stop
            .as_ref()
            .is_some_and(|s| s.load(Ordering::Acquire))
        {
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        self.budget
            .checked_sub(Duration::from_nanos(self.start.monotonic().nanos()))
            .filter(|d| !d.is_zero())
            .ok_or_else(|| io::ErrorKind::TimedOut.into())
    }
    // On Windows shutting down a cloned socket need not interrupt a
    // pending recv. Bound the time to observe cancellation independently
    // of the peer, always charging elapsed time to the original deadline.
    fn io<T>(
        &mut self,
        mut op: impl FnMut(&mut TcpStream, Duration) -> io::Result<T>,
    ) -> io::Result<T> {
        loop {
            let remaining = self.remaining()?;
            let timeout = if self.stop.is_some() {
                remaining.min(Duration::from_millis(100))
            } else {
                remaining
            };
            match op(&mut self.stream, timeout) {
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    continue
                }
                result => return result,
            }
        }
    }
}
impl Read for Deadline {
    fn read(&mut self, data: &mut [u8]) -> io::Result<usize> {
        self.io(|s, timeout| {
            s.set_read_timeout(Some(timeout))?;
            s.read(data)
        })
    }
}
impl Write for Deadline {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.io(|s, timeout| {
            s.set_write_timeout(Some(timeout))?;
            s.write(data)
        })
    }
    fn flush(&mut self) -> io::Result<()> {
        self.stream.set_write_timeout(Some(self.remaining()?))?;
        self.stream.flush()
    }
}

const LIMIT: usize = 16;
#[derive(Default)]
pub(super) struct Connections {
    workers: Vec<std::thread::JoinHandle<()>>,
    stop: Arc<AtomicBool>,
}
impl Connections {
    pub fn accept(
        &mut self,
        socket: TcpStream,
        server: Arc<ServerConfig>,
        port: Arc<VoterPort>,
        peers: [Peer; 2],
    ) {
        let start = SystemClock::new();
        self.workers.retain(|worker| !worker.is_finished());
        if self.workers.len() >= LIMIT || socket.set_nonblocking(false).is_err() {
            return;
        }
        let Ok(mut stream) = Deadline::new(socket, start) else {
            return;
        };
        stream.stop = Some(self.stop.clone());
        if let Ok(handle) = crate::daemon::worker::launch_worker("worth-net-peer", move || {
            let _answer = serve(server, stream, &port, &peers);
        }) {
            self.workers.push(handle);
        }
    }
}
impl Drop for Connections {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        for worker in self.workers.drain(..) {
            let _done = worker.join();
        }
    }
}
