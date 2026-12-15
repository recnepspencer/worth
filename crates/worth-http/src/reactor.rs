//! One owner per slab. Both real readiness and deterministic byte pipes
//! call step, including the unbuffered TLS handshake and record layer.
mod network;

use crate::{
    connection::{ParkedConn, Shared},
    live::Alarm,
    pending::Waiting,
    server, Error, TlsConfig, WorthHttpServer,
};
use crate::{ConnectionId, Progress, SlabReactor};
use std::{
    io::{self, Write},
    num::NonZeroUsize,
    sync::Arc,
    time::Duration,
};
use worth_query_decl::WorthProgram;
use worth_query_host::DeliveryCursor;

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

/// Whatever another thread publishes for this reactor. Each cursor raises
/// the poller once, however many peers are owed a turn, until the reactor
/// catches up.
struct Inbox {
    wakes: [DeliveryCursor<()>; 2],
}

impl Inbox {
    /// Call between waking and looking for work. Anything published later
    /// raises the poller again.
    fn rearm(&self) -> Result<(), Error> {
        for wake in &self.wakes {
            wake.changed().map_err(|_| Error::Transport)?;
        }
        Ok(())
    }
}

pub struct Reactor<'a, P> {
    server: &'a WorthHttpServer<P>,
    core: SlabReactor<ParkedConn>,
    inbox: Inbox,
    shared: Shared,
}
impl<P: WorthProgram> WorthHttpServer<P> {
    pub fn reactor(&self) -> Result<Reactor<'_, P>, Error> {
        let core = SlabReactor::new()?;
        let drains = self.attach(core.waker())?;
        let live = Arc::new(Alarm::new(NonZeroUsize::MIN));
        let updates = live.cursor();
        server::listen(&updates, core.waker())?;
        let waiting = Waiting::new(
            core.waker(),
            self.limits.max_concurrent_requests,
            self.limits.read_timeout,
        );
        Ok(Reactor {
            server: self,
            core,
            inbox: Inbox {
                wakes: [drains, updates],
            },
            shared: Shared { live, waiting },
        })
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
        core.insert(ParkedConn::new(permit, tls, now, server.limits))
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
        let now = self.now()?;
        let waiting = &self.shared.waiting;
        let server = self.server;
        let parked = self
            .core
            .next_timeout(now, |c| c.deadline(now, waiting, server));
        let expiry = waiting
            .next_wake()
            .map(|at| Duration::from_micros(u64::try_from(at.saturating_sub(now)).unwrap_or(0)));
        Ok(parked.into_iter().chain(expiry).min())
    }
    pub fn wait(&mut self, bound: Option<Duration>) -> Result<bool, Error> {
        let bound = bound.into_iter().chain(self.next_timeout()?).min();
        let woken = self.core.wait(bound)?;
        self.inbox.rearm()?;
        self.shared.waiting.turn(self.now()?)?;
        Ok(woken)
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
        self.shared.waiting.turn(now)?;
        let mut result = self.core.step(id, |conn, _waker, scratch| {
            drive(
                conn,
                self.server,
                &mut self.shared,
                now,
                input.split_at(turn.read_left.min(input.len())).0,
                turn,
                // HTTP download refills are bounded by the original 16 KiB
                // workspace. The binary edge also needs room for TLS overhead.
                scratch.get_mut(..SCRATCH).ok_or(Error::Transport)?,
            )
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
    shared: &mut Shared,
    now: i64,
    input: &[u8],
    turn: &mut Turn<'_, impl Write>,
    scratch: &mut [u8],
) -> Result<Progress, Error> {
    conn.prepare(now, server, &shared.waiting);
    let mut consumed = 0;
    // Drain the previous TLS record's work before decrypting another.
    // The caller retains the ciphertext until we report it consumed.
    // A pending connection keeps reading, or it would not see its peer leave.
    let drain_tls =
        conn.tls.is_some() && !conn.pending() && (conn.verifying() || !conn.deferred.is_empty());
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
            conn.consume(server, &mut plain, now, shared, &mut turn.verified_chunk);
            conn.flush(turn, scratch, now, server)?;
            // The last verified chunk may have already published the file
            // and drained its reply. Stop before the next pipelined finish.
            if plain.is_empty()
                || conn.wants_write()
                || conn.pending()
                || turn.verified_chunk
                || conn.finished()
            {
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
