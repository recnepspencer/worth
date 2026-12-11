use super::{ConnectionId, Error, Reactor, TlsConfig, LISTENER, SCRATCH, WAKE};
use mio::{
    net::{TcpListener, TcpStream},
    Events, Interest, Token,
};
use std::{
    collections::BTreeSet,
    io::{self, Read},
};
use worth_query_decl::WorthProgram;

struct Socket {
    io: TcpStream,
    id: ConnectionId,
}

impl<P: WorthProgram> Reactor<'_, P> {
    /// Own a TLS listener until the server's drain fence is raised and the
    /// final admitted connection has flushed or timed out.
    pub fn serve(mut self, mut listener: TcpListener, tls: &TlsConfig) -> Result<(), Error> {
        if self
            .connections
            .iter()
            .any(|(_, entry)| entry.socket.is_none())
        {
            return Err(Error::Configuration);
        }
        self.poll
            .registry()
            .register(&mut listener, LISTENER, Interest::READABLE)
            .map_err(|_| Error::Transport)?;
        self.run_listener(listener, tls)
    }

    fn run_listener(&mut self, mut listener: TcpListener, tls: &TlsConfig) -> Result<(), Error> {
        let mut events = Events::with_capacity(256);
        let mut buffer = Box::new([0u8; SCRATCH]);
        let mut listening = true;
        loop {
            if listening && self.server.draining() {
                self.poll
                    .registry()
                    .deregister(&mut listener)
                    .map_err(|_| Error::Transport)?;
                listening = false;
                self.accept_after = None;
            }
            if !listening && self.connections.is_empty() {
                return Ok(());
            }
            let timeout = self.next_timeout()?;
            match self.poll.poll(&mut events, timeout) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(Error::Transport),
                Ok(()) => {}
            }
            self.dispatch_ready(
                &events,
                listening.then_some(&listener),
                tls,
                buffer.as_mut(),
            )?;
        }
    }

    fn dispatch_ready(
        &mut self,
        events: &Events,
        listener: Option<&TcpListener>,
        tls: &TlsConfig,
        buffer: &mut [u8],
    ) -> Result<(), Error> {
        let mut ready = BTreeSet::new();
        let mut accepting = false;
        for event in events {
            match event.token() {
                LISTENER => accepting = true,
                WAKE => ready.extend(self.connections.iter().map(|(i, _)| i)),
                token => {
                    ready.insert(token.0);
                }
            }
        }
        let now = self.now()?;
        if let Some(listener) = listener
            && self.accept_after.map_or(accepting, |at| at <= now)
        {
            self.accept_ready(tls, || listener.accept().map(|(io, _)| io))?;
        }
        ready.extend(self.connections.iter().filter_map(|(i, entry)| {
            entry
                .conn
                .deadline()
                .is_some_and(|at| at <= now)
                .then_some(i)
        }));
        for index in ready {
            let Some(entry) = self.connections.get_mut(index) else {
                continue;
            };
            let id = ConnectionId {
                index,
                generation: entry.generation,
            };
            let io = entry.socket.take().ok_or(Error::Transport)?;
            let mut socket = Socket { io, id };
            if self.service(&mut socket, buffer).unwrap_or(false) {
                self.connections
                    .get_mut(index)
                    .ok_or(Error::Transport)?
                    .socket = Some(socket.io);
            } else {
                self.disconnect(id);
            }
        }
        Ok(())
    }

    /// Drain a nonblocking source of accepted sockets into this reactor.
    /// This also permits a listener handoff before entering serve.
    pub fn accept_ready(
        &mut self,
        tls: &TlsConfig,
        mut next: impl FnMut() -> io::Result<TcpStream>,
    ) -> Result<(), Error> {
        self.accept_after = None;
        // Bound even a burst of resets so the ready cohort still runs.
        for _ in 0..64 {
            match next() {
                Ok(io) => self.register_socket(tls, io)?,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(e) if retry_accept(e.kind()) => continue,
                Err(_) => {
                    // Resource pressure can leave the accept queue readable
                    // without another edge. Retry on the poller's timer.
                    self.accept_after = Some(self.now()?.saturating_add(50_000));
                    return Ok(());
                }
            }
            if self.server.draining() {
                return Ok(());
            }
        }
        self.accept_after = Some(self.now()?);
        Ok(())
    }

    fn register_socket(&mut self, tls: &TlsConfig, mut io: TcpStream) -> Result<(), Error> {
        let id = match self.connect(Some(tls)) {
            Ok(id) => id,
            Err(Error::Busy | Error::Draining) => return Ok(()),
            Err(e) => return Err(e),
        };
        if self
            .poll
            .registry()
            .register(&mut io, Token(id.index), Interest::READABLE)
            .is_err()
        {
            self.disconnect(id);
        } else {
            self.connections
                .get_mut(id.index)
                .ok_or(Error::Transport)?
                .socket = Some(io);
        }
        Ok(())
    }

    fn service(&mut self, socket: &mut Socket, buffer: &mut [u8]) -> Result<bool, Error> {
        let mut progress = self.step(socket.id, &[], &mut socket.io)?;
        while !progress.closed && !progress.wants_write {
            match socket.io.read(buffer) {
                Ok(0) => return Ok(false),
                Ok(n) => {
                    progress = self.step(
                        socket.id,
                        buffer.get(..n).ok_or(Error::Transport)?,
                        &mut socket.io,
                    )?
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Ok(false),
            }
        }
        if progress.closed {
            return Ok(false);
        }
        let interest = if progress.wants_write {
            Interest::WRITABLE
        } else {
            Interest::READABLE
        };
        self.poll
            .registry()
            .reregister(&mut socket.io, Token(socket.id.index), interest)
            .map_err(|_| Error::Transport)?;
        Ok(true)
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
