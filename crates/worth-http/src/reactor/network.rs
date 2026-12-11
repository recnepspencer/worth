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
        if !self.connections.is_empty() {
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
        for event in events {
            match event.token() {
                LISTENER => {
                    if let Some(listener) = listener {
                        self.accept(listener, tls)?;
                    }
                }
                WAKE => ready.extend(self.connections.iter().map(|(i, _)| i)),
                token => {
                    ready.insert(token.0);
                }
            }
        }
        let now = self.now()?;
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

    fn accept(&mut self, listener: &TcpListener, tls: &TlsConfig) -> Result<(), Error> {
        loop {
            let mut io = match listener.accept() {
                Ok((io, _)) => io,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(Error::Transport),
            };
            let id = match self.connect(Some(tls)) {
                Ok(id) => id,
                Err(Error::Busy) => continue,
                Err(Error::Draining) => return Ok(()),
                Err(e) => return Err(e),
            };
            self.poll
                .registry()
                .register(&mut io, Token(id.index), Interest::READABLE)
                .map_err(|_| Error::Transport)?;
            self.connections
                .get_mut(id.index)
                .ok_or(Error::Transport)?
                .socket = Some(io);
        }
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
