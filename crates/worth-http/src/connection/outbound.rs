//! Control replies are never coalesced. A lagging peer replaces only
//! *whole*, not yet started, live frames with the current shared reset.
use super::ParkedConn;
use crate::{
    live::Slot,
    router::media::{Data, Reply},
    server::{Caller, Permit},
    tls::Tls,
    BackpressurePolicy, Error, HttpLimits, WorthHttpServer,
};
use bytes::{Buf, Bytes};
use std::{
    collections::VecDeque,
    io::{self, Read, Write},
    sync::Arc,
};
use worth_query_decl::WorthProgram;
use worth_query_host::Timestamp;

// The one fixed HTTP preamble is independent of the stream's frame budget.
enum Packet {
    Head,
    Live(Arc<Slot>),
    Field(Box<Transfer>),
    Control,
}

struct Transfer {
    data: Data,
    caller: Caller,
    _permit: Permit,
}

#[derive(Default)]
pub(super) struct Outbound {
    packets: VecDeque<(Bytes, Packet)>,
    encrypted: usize,
    partial: bool,
}

impl Transfer {
    // Only refill after the previous bytes (including TLS ciphertext) have
    // drained. The final chunk retains the pin until it too has drained.
    fn refill(&mut self, scratch: &mut [u8], limit: usize) -> Result<Option<Bytes>, Error> {
        let next = match &mut self.data {
            Data::Secret(bytes) if !bytes.is_empty() => bytes.split_to(bytes.len().min(limit)),
            Data::Blob(reader) if reader.limit() > 0 => {
                let n = scratch.len().min(limit);
                let n = reader
                    .read(scratch.get_mut(..n).ok_or(Error::Transport)?)
                    .map_err(|_| Error::Transport)?;
                if n == 0 {
                    return Err(Error::Transport);
                }
                Bytes::copy_from_slice(scratch.get(..n).ok_or(Error::Transport)?)
            }
            Data::Blob(_) | Data::Secret(_) | Data::Empty => {
                return Ok(None);
            }
        };
        Ok(Some(next))
    }
}

impl Outbound {
    pub fn transfer(&mut self, reply: Reply, close: bool, caller: Caller, permit: Permit) {
        self.packets.push_back((
            reply.head(close),
            Packet::Field(Box::new(Transfer {
                data: reply.data,
                caller,
                _permit: permit,
            })),
        ));
    }

    pub fn transferring(&self) -> bool {
        matches!(self.packets.front(), Some((_, Packet::Field(_))))
    }

    pub fn queued(&self) -> crate::RecordStats {
        self.packets
            .iter()
            .filter(|(_, kind)| !matches!(kind, Packet::Head))
            .map(|(data, _)| data.len())
            .collect()
    }

    /// When the authority to send the first packet ends: a download's
    /// caller expires, or its standing may lapse.
    pub fn boundary<P: WorthProgram>(
        &self,
        server: &WorthHttpServer<P>,
        now: Timestamp,
    ) -> Option<Timestamp> {
        match &self.packets.front()?.1 {
            Packet::Live(owner) => owner.boundary(),
            Packet::Field(transfer) => {
                let caller = &transfer.caller;
                let standing = server.standing_deadline(caller, now);
                caller.expires_at().into_iter().chain(standing).min()
            }
            Packet::Head | Packet::Control => None,
        }
    }

    pub fn empty(&self) -> bool {
        self.packets.is_empty()
    }

    pub fn preamble(&mut self, head: Bytes) {
        self.packets.push_back((head, Packet::Head));
    }

    pub fn control(&mut self, bytes: Bytes) {
        self.packets.push_back((bytes, Packet::Control));
    }

    pub fn push(
        &mut self,
        bytes: Bytes,
        reset: Option<(Bytes, Arc<Slot>)>,
        limits: HttpLimits,
    ) -> Result<(), Error> {
        let fits = |q: &Self, data: &Bytes| {
            let queued = q.queued();
            queued.frames < limits.max_queued_frames
                && data.len() <= limits.max_queued_bytes.saturating_sub(queued.bytes)
        };
        if fits(self, &bytes) {
            let kind = reset.map_or(Packet::Control, |(_, owner)| Packet::Live(owner));
            self.packets.push_back((bytes, kind));
            return Ok(());
        }
        if limits.backpressure == BackpressurePolicy::CoalesceOrReset
            && let Some((reset, owner)) = reset
        {
            self.discard_unstarted();
            if fits(self, &reset) {
                self.packets.push_back((reset, Packet::Live(owner)));
                return Ok(());
            }
        }
        Err(Error::Busy)
    }

    /// The first packet retains its own delivery fence until its last
    /// byte leaves, even if the peer unsubscribes or switches queries.
    pub fn discard_unstarted(&mut self) {
        let mut first = self.partial || self.encrypted != 0;
        self.packets
            .retain(|(_, kind)| std::mem::take(&mut first) || !matches!(kind, Packet::Live(_)));
    }

    /// An incomplete frame or an already encrypted record cannot be
    /// replaced on the same connection. Abort it without another write.
    pub fn purge(&mut self, tls: &Option<Box<Tls>>) -> bool {
        let safe = !self.partial && tls.as_ref().is_none_or(|t| t.pending.is_empty());
        self.packets
            .retain(|(_, kind)| matches!(kind, Packet::Head));
        safe
    }

    fn advance(&mut self, n: usize, scratch: &mut [u8], limit: usize) -> Result<(), Error> {
        let (bytes, kind) = self.packets.front_mut().ok_or(Error::Transport)?;
        bytes.advance(n);
        self.partial = !bytes.is_empty();
        if !self.partial {
            if let Packet::Field(transfer) = kind
                && let Some(next) = transfer.refill(scratch, limit)?
            {
                *bytes = next;
            } else {
                self.packets.pop_front();
            }
        }
        Ok(())
    }

    /// Sets `moved` if the writer took any bytes, even if this then fails.
    fn flush(
        &mut self,
        writer: &mut impl Write,
        tls: &mut Option<Box<Tls>>,
        scratch: &mut [u8],
        moved: &mut bool,
        limits: HttpLimits,
        authorized: &dyn Fn(Option<&Slot>, Option<&Caller>) -> bool,
    ) -> Result<(), Error> {
        loop {
            // A data wake schedules another evaluation. Only loss of
            // authority fences output, including pending ciphertext.
            if let Some((_, kind)) = self.packets.front() {
                let (owner, caller) = match kind {
                    Packet::Live(owner) => (Some(owner.as_ref()), None),
                    Packet::Field(transfer) => (None, Some(&transfer.caller)),
                    Packet::Control | Packet::Head => (None, None),
                };
                if !authorized(owner, caller) {
                    return Err(Error::Unauthorized);
                }
            }
            if let Some(tls) = tls.as_mut()
                && !tls.pending.is_empty()
            {
                let n = write(writer, &tls.pending)?;
                if n == 0 {
                    break;
                }
                tls.pending.drain(..n);
                if tls.pending.is_empty() {
                    tls.pending = Vec::new();
                    if self.encrypted != 0 {
                        let n = std::mem::take(&mut self.encrypted);
                        self.advance(n, scratch, limits.max_queued_bytes)?;
                    }
                }
            } else if let Some((bytes, _)) = self.packets.front_mut() {
                if let Some(tls) = tls.as_mut() {
                    if !tls.ready {
                        break;
                    }
                    // Keep the whole application frame charged until the
                    // corresponding encrypted record has left userspace.
                    let n = bytes.len().min(16000);
                    tls.encrypt(bytes.get(..n).ok_or(Error::Transport)?, scratch)?;
                    self.encrypted = n;
                    continue;
                }
                let n = write(writer, bytes)?;
                if n == 0 {
                    break;
                }
                self.advance(n, scratch, limits.max_queued_bytes)?;
            } else {
                self.packets = VecDeque::new();
                return Ok(());
            }
            *moved = true;
        }
        Ok(())
    }
}

fn write(writer: &mut impl Write, bytes: &[u8]) -> Result<usize, Error> {
    match writer.write(bytes) {
        Ok(0) => Err(Error::Transport),
        Ok(n) => Ok(n),
        Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(0),
        Err(_) => Err(Error::Transport),
    }
}

impl ParkedConn {
    pub(crate) fn flush<P: WorthProgram>(
        &mut self,
        writer: &mut impl Write,
        scratch: &mut [u8],
        now: Timestamp,
        server: &WorthHttpServer<P>,
    ) -> Result<(), Error> {
        let limits = server.limits;
        let mut moved = false;
        while !self.abort {
            let transferring = self.out.transferring();
            let result = self.out.flush(
                writer,
                &mut self.tls,
                scratch,
                &mut moved,
                limits,
                &|owner, caller| {
                    let current = self.peer.as_ref().map(|peer| peer.slot().as_ref());
                    self.mode.authorized(server, caller, owner.or(current), now)
                },
            );
            if transferring && !self.out.transferring() && matches!(self.mode, super::Mode::Http) {
                self.deadlines.restart_read(now, limits.read_timeout);
            }
            if !matches!(result, Err(Error::Unauthorized)) {
                let left = self.wants_write();
                self.deadlines
                    .flushed(now, limits.write_timeout, moved, left);
                return result;
            }
            if self.out.transferring() {
                self.abort = true;
                break;
            }
            self.revoke(limits);
        }
        Ok(())
    }
}
