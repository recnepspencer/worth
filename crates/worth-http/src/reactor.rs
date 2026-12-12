//! One owner per slab. Both real readiness and deterministic byte pipes
//! call step, including the unbuffered TLS handshake and record layer.
mod network;

use crate::{connection::ParkedConn, Error, TlsConfig, WorthHttpServer};
use crate::{ConnectionId, Progress, SlabReactor};
use mio::Waker;
use std::{
    io::{self, Write},
    sync::Arc,
    time::Duration,
};
use worth_query_decl::WorthProgram;
const SCRATCH: usize = 16384;

const QUANTUM: usize = 128 * 1024;

// One budget spans every read, plaintext write and TLS record on a
// ready socket until the next poll. Keep it off the parked connection.
struct Turn<'a, W> {
    output: &'a mut W,
    read_left: usize,
    write_left: usize,
    verified_chunk: bool,
    network: bool,
}

impl<'a, W> Turn<'a, W> {
    fn new(output: &'a mut W) -> Self {
        Self {
            output,
            read_left: QUANTUM,
            write_left: QUANTUM,
            verified_chunk: false,
            network: false,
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

pub struct Reactor<'a, P> {
    server: &'a WorthHttpServer<P>,
    core: SlabReactor<ParkedConn>,
}
impl<P: WorthProgram> WorthHttpServer<P> {
    pub fn reactor(&self) -> Result<Reactor<'_, P>, Error> {
        let core = SlabReactor::new()?;
        self.attach(core.waker())?;
        Ok(Reactor { server: self, core })
    }
}
impl<P: WorthProgram> Reactor<'_, P> {
    /// Connect a byte pipe, either carrying TLS records or already decrypted.
    pub fn connect(&mut self, tls: Option<&TlsConfig>) -> Result<ConnectionId, Error> {
        let now = self.now()?;
        Self::admit(self.server, &mut self.core, tls, now)
    }
    fn admit(
        server: &WorthHttpServer<P>,
        core: &mut SlabReactor<ParkedConn>,
        tls: Option<&TlsConfig>,
        now: i64,
    ) -> Result<ConnectionId, Error> {
        let permit = server.admit(true)?;
        let tls = tls.map(|cfg| cfg.open().map(Box::new)).transpose()?;
        let read = server.limits.read_timeout.as_micros();
        let deadline = now.saturating_add(i64::try_from(read).unwrap_or(i64::MAX));
        let conn = ParkedConn::new(permit, tls, deadline);
        core.insert(conn)
    }
    pub fn disconnect(&mut self, id: ConnectionId) {
        self.core.disconnect(id)
    }
    pub fn parked_bytes(&self) -> usize {
        self.core.parked_bytes()
    }
    fn now(&self) -> Result<i64, Error> {
        Ok(self.server.home.clock()?.unix_micros())
    }
    pub fn next_timeout(&self) -> Result<Option<Duration>, Error> {
        Ok(self.core.next_timeout(self.now()?, ParkedConn::deadline))
    }
    pub fn wait(&mut self, bound: Option<Duration>) -> Result<bool, Error> {
        self.core
            .wait(bound.into_iter().chain(self.next_timeout()?).min())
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
        let mut result = self.core.step(id, |conn, waker, scratch| {
            let mut progress = drive(
                conn,
                self.server,
                waker,
                now,
                input.split_at(turn.read_left.min(input.len())).0,
                turn,
                // HTTP download refills are bounded by the original 16 KiB
                // workspace. The binary edge also needs room for TLS overhead.
                scratch.get_mut(..SCRATCH).ok_or(Error::Transport)?,
            )?;
            // The slab normally retires a closed connection immediately.
            // Retain only a flushed HTTP refusal on a real socket until
            // the network owner can half-close and discard the upload tail.
            if turn.network && progress.closed && conn.refused && !conn.abort {
                conn.discard_left = QUANTUM;
                conn.read_deadline = Some(now.saturating_add(250_000));
                progress.closed = false;
                progress.needs_step = true;
            }
            Ok(progress)
        });
        if let Ok(progress) = &mut result {
            turn.read_left -= progress.consumed;
            progress.needs_step |= !progress.closed
                && turn.exhausted()
                && (progress.wants_write || progress.consumed < input.len());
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
                tls.receive_into(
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
