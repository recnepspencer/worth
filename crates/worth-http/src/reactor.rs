//! One owner per slab. Both real readiness and deterministic byte pipes
//! call step, including the unbuffered TLS handshake and record layer.
mod network;

use crate::{connection::ParkedConn, Error, TlsConfig, WorthHttpServer};
use mio::{Poll, Token, Waker};
use slab::Slab;
use std::{
    io::{self, Write},
    sync::Arc,
    time::Duration,
};
use worth_query_decl::WorthProgram;

const WAKE: Token = Token(usize::MAX);
const LISTENER: Token = Token(usize::MAX - 1);
const SCRATCH: usize = 16384;
const QUANTUM: usize = 128 * 1024;

// One budget spans every read, plaintext write and TLS record on a
// ready socket until the next poll. Keep it off the parked connection.
struct Turn<'a, W> {
    output: &'a mut W,
    read_left: usize,
    write_left: usize,
    verified_chunk: bool,
}

impl<'a, W> Turn<'a, W> {
    fn new(output: &'a mut W) -> Self {
        Self {
            output,
            read_left: QUANTUM,
            write_left: QUANTUM,
            verified_chunk: false,
        }
    }

    fn exhausted(&self) -> bool {
        self.read_left == 0 || self.write_left == 0 || self.verified_chunk
    }
}

impl<W: Write> Write for Turn<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.write_left == 0 {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let n = self
            .output
            .write(bytes.split_at(self.write_left.min(bytes.len())).0)?;
        self.write_left -= n;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ConnectionId {
    index: usize,
    generation: u64,
}

// v2-guard: plain-data
#[derive(Debug)]
pub struct Progress {
    /// Bytes accepted from the supplied input slice. A refusal leaves
    /// the rest unread. A pipelined request waits for the previous reply.
    pub consumed: usize,
    pub queued_bytes: usize,
    pub queued_frames: usize,
    pub wants_write: bool,
    /// The connection yielded with work left. Step again without waiting for I/O.
    pub needs_step: bool,
    pub closed: bool,
}

struct Entry {
    generation: u64,
    conn: ParkedConn,
    socket: Option<mio::net::TcpStream>,
}

pub struct Reactor<'a, P> {
    server: &'a WorthHttpServer<P>,
    poll: Poll,
    waker: Arc<Waker>,
    connections: Slab<Entry>,
    accept_after: Option<i64>,
    generation: u64,
    scratch: Box<[u8; SCRATCH]>,
}

impl<P: WorthProgram> WorthHttpServer<P> {
    pub fn reactor(&self) -> Result<Reactor<'_, P>, Error> {
        let poll = Poll::new().map_err(|_| Error::Transport)?;
        let waker = Arc::new(Waker::new(poll.registry(), WAKE).map_err(|_| Error::Transport)?);
        self.attach(&waker)?;
        Ok(Reactor {
            server: self,
            poll,
            waker,
            connections: Slab::new(),
            accept_after: None,
            generation: 0,
            scratch: Box::new([0; SCRATCH]),
        })
    }
}

impl<P: WorthProgram> Reactor<'_, P> {
    /// Connect a byte pipe, either carrying TLS records or already decrypted.
    pub fn connect(&mut self, tls: Option<&TlsConfig>) -> Result<ConnectionId, Error> {
        let permit = self.server.admit(true)?;
        let tls = tls.map(|cfg| cfg.open().map(Box::new)).transpose()?;
        let now = self.now()?;
        let read = self.server.limits.read_timeout.as_micros();
        let deadline = now.saturating_add(i64::try_from(read).unwrap_or(i64::MAX));
        let conn = ParkedConn::new(permit, tls, deadline);
        self.generation = self.generation.checked_add(1).ok_or(Error::Busy)?;
        let generation = self.generation;
        let index = self.connections.insert(Entry {
            generation,
            conn,
            socket: None,
        });
        Ok(ConnectionId { index, generation })
    }

    pub fn disconnect(&mut self, id: ConnectionId) {
        if self
            .connections
            .get(id.index)
            .is_some_and(|entry| entry.generation == id.generation)
        {
            self.connections.remove(id.index);
        }
    }

    /// The flat slab entry, excluding heap allocations measured separately.
    pub const fn parked_bytes(&self) -> usize {
        std::mem::size_of::<Entry>()
    }

    fn now(&self) -> Result<i64, Error> {
        Ok(self.server.home.clock()?.unix_micros())
    }

    pub fn next_timeout(&self) -> Result<Option<Duration>, Error> {
        let now = self.now()?;
        let next = self
            .connections
            .iter()
            .filter_map(|(_, entry)| entry.conn.deadline())
            .chain(self.accept_after)
            .min();
        Ok(
            next.map(|at| {
                Duration::from_micros(u64::try_from(at.saturating_sub(now)).unwrap_or(0))
            }),
        )
    }

    /// Wait on the same wake source as the listener, capped by an optional
    /// embedding deadline. A zero bound only drains already posted events.
    pub fn wait(&mut self, bound: Option<Duration>) -> Result<bool, Error> {
        let mut events = mio::Events::with_capacity(8);
        let timeout = bound.into_iter().chain(self.next_timeout()?).min();
        self.poll
            .poll(&mut events, timeout)
            .map_err(|_| Error::Transport)?;
        Ok(events.iter().any(|event| event.token() == WAKE))
    }

    /// Advance one connection. Pass an empty slice for a timer, writable
    /// event or dirty wake. A turn accepts and writes at most 128 KiB
    /// each and verifies at most one resumed chunk. Resubmit unconsumed
    /// input and drive pending writes again.
    pub fn step(
        &mut self,
        id: ConnectionId,
        input: &[u8],
        output: &mut impl Write,
    ) -> Result<Progress, Error> {
        self.advance(id, input, &mut Turn::new(output))
    }

    fn advance(
        &mut self,
        id: ConnectionId,
        input: &[u8],
        turn: &mut Turn<'_, impl Write>,
    ) -> Result<Progress, Error> {
        let now = self.now()?;
        let entry = self
            .connections
            .get_mut(id.index)
            .filter(|entry| entry.generation == id.generation)
            .ok_or(Error::Missing)?;
        let mut result = drive(
            &mut entry.conn,
            self.server,
            &self.waker,
            now,
            input.split_at(turn.read_left.min(input.len())).0,
            turn,
            self.scratch.as_mut(),
        );
        if let Ok(progress) = &mut result {
            turn.read_left -= progress.consumed;
            progress.needs_step |= !progress.closed
                && turn.exhausted()
                && (progress.wants_write || progress.consumed < input.len());
        }
        if result.as_ref().ok().is_none_or(|p| p.closed) {
            self.disconnect(id);
        }
        result
    }
}

fn drive<P: WorthProgram>(
    conn: &mut ParkedConn,
    server: &WorthHttpServer<P>,
    waker: &Arc<Waker>,
    now: i64,
    input: &[u8],
    turn: &mut Turn<'_, impl Write>,
    scratch: &mut [u8],
) -> Result<Progress, Error> {
    conn.prepare(now, server);
    let mut consumed = 0;
    // Drain the previous TLS record's work before decrypting another.
    // The caller retains the ciphertext until we report it consumed.
    let drain_tls = conn.tls.is_some() && (conn.verifying() || !conn.deferred.is_empty());
    if !conn.finished() {
        let mut deferred = std::mem::take(&mut conn.deferred);
        let mut plain = if let Some(tls) = conn.tls.as_mut() {
            if !drain_tls && !input.is_empty() {
                consumed = input.len().min(SCRATCH);
                tls.receive(
                    input.get(..consumed).ok_or(Error::Transport)?,
                    scratch,
                    &mut deferred,
                )?;
            }
            deferred.as_slice()
        } else {
            input
        };
        let original = plain.len();
        loop {
            conn.consume(server, &mut plain, now, waker, &mut turn.verified_chunk);
            conn.flush(turn, scratch, now, server)?;
            // The last verified chunk may have already published the file
            // and drained its reply. Stop before the next pipelined finish.
            if plain.is_empty() || conn.wants_write() || turn.verified_chunk || conn.finished() {
                break;
            }
        }
        if conn.tls.is_some() {
            if plain.len() > SCRATCH * 2 {
                return Err(Error::TooLarge);
            }
            conn.deferred.extend_from_slice(plain);
        } else {
            consumed = original - plain.len();
        }
    }
    let (queued_frames, queued_bytes) = conn.queued();
    Ok(Progress {
        consumed,
        queued_frames,
        queued_bytes,
        wants_write: conn.wants_write(),
        needs_step: !conn.finished()
            && (conn.verifying()
                || (turn.verified_chunk && !conn.deferred.is_empty())
                || (drain_tls && !input.is_empty() && !conn.wants_write())),
        closed: conn.finished(),
    })
}
