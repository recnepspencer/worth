use super::{ConnectionId, Error, Reactor, TlsConfig, Turn, SCRATCH};
use mio::{
    net::{TcpListener, TcpStream},
    Events, Interest,
};
use std::{
    collections::BTreeSet,
    io::{self, Read},
    time::Duration,
};
use worth_query_decl::WorthProgram;
struct Socket {
    io: TcpStream,
    id: ConnectionId,
}
impl<P: WorthProgram> Reactor<'_, P> {
    pub fn serve(mut self, mut listener: TcpListener, tls: &TlsConfig) -> Result<(), Error> {
        self.core.listen(&mut listener)?;
        let mut events = Events::with_capacity(256);
        let mut buffer = Box::new([0u8; SCRATCH]);
        let mut listener = Some(listener);
        let mut pending = BTreeSet::new();
        loop {
            if self.server.draining() {
                listener = None;
                self.core.stop_accepting();
            }
            if listener.is_none() && self.core.is_empty() {
                return Ok(());
            }
            self.dispatch(
                &mut events,
                listener.as_ref(),
                tls,
                buffer.as_mut(),
                &mut pending,
            )?;
        }
    }

    fn dispatch(
        &mut self,
        events: &mut Events,
        listener: Option<&TcpListener>,
        tls: &TlsConfig,
        buffer: &mut [u8],
        pending: &mut BTreeSet<ConnectionId>,
    ) -> Result<(), Error> {
        // A yielded socket may get no further readiness edge.
        let timeout = if pending.is_empty() {
            self.next_timeout()?
        } else {
            Some(Duration::ZERO)
        };
        self.core.ready(events, timeout)?;
        let (accepting, ready) = self.core.dispatch(events, self.now()?, |c| c.deadline());
        if accepting && let Some(listener) = listener {
            self.accept_ready(tls, || listener.accept().map(|(io, _)| io))?;
        }
        let mut cohort = std::mem::take(pending);
        cohort.extend(ready.into_iter().map(|(id, _)| id));
        for id in cohort {
            self.service_ready(id, buffer, pending)?;
        }

        Ok(())
    }
    fn service_ready(
        &mut self,
        id: ConnectionId,
        buffer: &mut [u8],
        pending: &mut BTreeSet<ConnectionId>,
    ) -> Result<(), Error> {
        let mut socket = Socket {
            io: self.core.take_socket(id)?,
            id,
        };
        match self.service(&mut socket, buffer) {
            Ok(Some((interest, yielded))) if self.core.rearm(id, socket.io, interest).is_ok() => {
                if yielded {
                    pending.insert(id);
                }
            }
            _ => self.disconnect(id),
        }
        Ok(())
    }
    pub fn accept_ready(
        &mut self,
        tls: &TlsConfig,
        next: impl FnMut() -> io::Result<TcpStream>,
    ) -> Result<(), Error> {
        let now = self.now()?;
        let server = self.server;
        self.core.accept_ready(now, next, |core| {
            match Self::admit(server, core, Some(tls), now) {
                Ok(id) => Ok(Some(id)),
                Err(Error::Busy | Error::Draining) => Ok(None),
                Err(e) => Err(e),
            }
        })
    }
    fn service(
        &mut self,
        socket: &mut Socket,
        buffer: &mut [u8],
    ) -> Result<Option<(Interest, bool)>, Error> {
        let conn = self.core.get_mut(socket.id)?;
        if conn.discard_left != 0 {
            let now = self.server.home.clock()?.unix_micros();
            if self.server.draining() || conn.read_deadline.is_none_or(|end| now >= end) {
                return Ok(None);
            }
            return Ok(discard_tail(&mut socket.io, buffer, &mut conn.discard_left));
        }
        let mut turn = Turn::new(&mut socket.io);
        turn.network = true;
        let mut progress = self.advance(socket.id, &[], &mut turn)?;
        while !progress.closed && !progress.wants_write && !progress.needs_step && !turn.exhausted()
        {
            let limit = turn.read_left.min(buffer.len());
            match turn.output.read(buffer.split_at_mut(limit).0) {
                Ok(0) => return Ok(None),
                Ok(n) => {
                    progress = self.advance(
                        socket.id,
                        buffer.get(..n).ok_or(Error::Transport)?,
                        &mut turn,
                    )?
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Ok(None),
            }
        }
        if progress.closed {
            return Ok(None);
        }
        if progress.needs_step && self.core.get_mut(socket.id)?.discard_left != 0 {
            turn.output
                .shutdown(std::net::Shutdown::Write)
                .map_err(|_| Error::Transport)?;
        }
        let yielded = turn.exhausted() || progress.needs_step;
        let interest = if progress.wants_write {
            Interest::WRITABLE
        } else {
            Interest::READABLE
        };
        Ok(Some((interest, yielded)))
    }
}

fn discard_tail(
    io: &mut TcpStream,
    buffer: &mut [u8],
    left: &mut usize,
) -> Option<(Interest, bool)> {
    // Discard ciphertext only. No new request may be dispatched.
    // A fixed deadline and one read quantum bound the entire drain.
    while *left != 0 {
        let limit = buffer.len().min(*left);
        match io.read(buffer.split_at_mut(limit).0) {
            Ok(0) => break,
            Ok(n) => *left -= n,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                return Some((Interest::READABLE, false));
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {
                return Some((Interest::READABLE, true));
            }
            Err(_) => break,
        }
    }
    None
}
