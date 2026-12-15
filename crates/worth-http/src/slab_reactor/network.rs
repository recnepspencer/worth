use super::{ConnectionId, Error, SlabReactor, LISTENER, WAKE};
use mio::{
    net::{TcpListener, TcpStream},
    Events, Interest, Token,
};
use std::{collections::BTreeSet, io, time::Duration};
use worth_query_host::Timestamp;

/// How long a refused accept waits before the poller retries it.
const ACCEPT_RETRY: Duration = Duration::from_millis(50);

impl<C> SlabReactor<C> {
    pub fn stop_accepting(&mut self) {
        self.accept_after = None;
    }
    pub fn listen(&self, listener: &mut TcpListener) -> Result<(), Error> {
        if self.connections.iter().any(|(_, e)| e.socket.is_none()) {
            return Err(Error::Configuration);
        }
        self.poll
            .registry()
            .register(listener, LISTENER, Interest::READABLE)
            .map_err(|_| Error::Transport)
    }
    pub fn ready(&mut self, events: &mut Events, timeout: Option<Duration>) -> Result<(), Error> {
        match self.poll.poll(events, timeout) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => Ok(()),
            Err(_) => Err(Error::Transport),
        }
    }
    pub fn dispatch(
        &self,
        events: &Events,
        now: Timestamp,
        deadline: impl Fn(&C) -> Option<Timestamp>,
    ) -> (bool, Vec<(ConnectionId, bool)>) {
        let (mut ready, accepting, writable) = self.readiness(events);
        ready.extend(self.connections.iter().filter_map(|(i, e)| {
            let due = deadline(&e.conn).is_some_and(|at| at.is_expired_at(now));
            due.then_some(i)
        }));
        let ids = ready
            .into_iter()
            .filter_map(|index| {
                let entry = self.connections.get(index)?;
                let id = ConnectionId {
                    index,
                    generation: entry.generation,
                };
                Some((id, writable.contains(&index)))
            })
            .collect();
        let retry = self.accept_after;
        (retry.map_or(accepting, |at| at.is_expired_at(now)), ids)
    }
    fn readiness(&self, events: &Events) -> (BTreeSet<usize>, bool, BTreeSet<usize>) {
        let mut ready = BTreeSet::new();
        let mut writable = BTreeSet::new();
        let mut accepting = false;
        for event in events {
            match event.token() {
                LISTENER => accepting = true,
                WAKE => ready.extend(self.connections.iter().map(|(i, _)| i)),
                token => {
                    ready.insert(token.0);
                    if event.is_writable() {
                        writable.insert(token.0);
                    }
                }
            }
        }
        (ready, accepting, writable)
    }
    pub fn take_socket(&mut self, id: ConnectionId) -> Result<TcpStream, Error> {
        self.connections
            .get_mut(id.index)
            .filter(|e| e.generation == id.generation)
            .and_then(|e| e.socket.take())
            .ok_or(Error::Missing)
    }
    pub fn rearm(
        &mut self,
        id: ConnectionId,
        mut io: TcpStream,
        interest: Interest,
    ) -> Result<(), Error> {
        let entry = self
            .connections
            .get_mut(id.index)
            .filter(|e| e.generation == id.generation)
            .ok_or(Error::Missing)?;
        self.poll
            .registry()
            .reregister(&mut io, Token(id.index), interest)
            .map_err(|_| Error::Transport)?;
        entry.socket = Some(io);
        Ok(())
    }
    fn register_socket(&mut self, id: ConnectionId, mut io: TcpStream) -> Result<(), Error> {
        let entry = self
            .connections
            .get_mut(id.index)
            .filter(|e| e.generation == id.generation)
            .ok_or(Error::Missing)?;
        // Windows lacks TCP_NOTSENT_LOWAT. All platforms also limit each
        // writable turn to one record and reprioritize before the next one.
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if low_water(&io).is_err() {
            self.disconnect(id);
            return Ok(());
        }
        if self
            .poll
            .registry()
            .register(&mut io, Token(id.index), Interest::READABLE)
            .is_err()
        {
            self.disconnect(id);
        } else {
            entry.socket = Some(io);
        }
        Ok(())
    }
    pub fn accept_ready<E: From<Error>>(
        &mut self,
        now: Timestamp,
        mut next: impl FnMut() -> io::Result<TcpStream>,
        mut admit: impl FnMut(&mut Self) -> Result<Option<ConnectionId>, E>,
    ) -> Result<(), E> {
        self.accept_after = None;
        // Bound even a burst of resets so the ready cohort still runs.
        for _ in 0..64 {
            match next() {
                Ok(io) => {
                    if let Some(id) = admit(self)? {
                        self.register_socket(id, io)?;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(e) if retry_accept(e.kind()) => continue,
                Err(_) => {
                    // Resource pressure can leave the accept queue readable
                    // without another edge. Retry on the poller's timer.
                    self.accept_after = Some(now.saturating_add_duration(ACCEPT_RETRY));
                    return Ok(());
                }
            }
        }
        self.accept_after = Some(now);
        Ok(())
    }
}
fn retry_accept(kind: io::ErrorKind) -> bool {
    matches!(
        kind,
        io::ErrorKind::Interrupted
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
    )
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn low_water(io: &TcpStream) -> nix::Result<()> {
    use nix::{
        libc,
        sys::socket::{setsockopt, sockopt::SetStruct},
    };
    #[cfg(target_os = "linux")]
    const TCP_NOTSENT_LOWAT: libc::c_int = libc::TCP_NOTSENT_LOWAT;
    // Darwin <netinet/tcp.h>, absent from libc's Apple bindings.
    #[cfg(target_os = "macos")]
    const TCP_NOTSENT_LOWAT: libc::c_int = 0x201;
    #[derive(Clone, Copy, Debug)]
    struct NotSentLowWater;
    nix::setsockopt_impl!(
        NotSentLowWater,
        libc::IPPROTO_TCP,
        TCP_NOTSENT_LOWAT,
        u32,
        SetStruct<u32>
    );
    setsockopt(io, NotSentLowWater, &16384)
}
