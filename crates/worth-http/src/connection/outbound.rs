//! Control replies are never coalesced. A lagging peer replaces only
//! *whole*, not yet started, live frames with the current shared reset.
use super::{Mode, ParkedConn};
use crate::{live::Peer, tls::Tls, BackpressurePolicy, Error, HttpLimits, WorthHttpServer};
use bytes::{Buf, Bytes};
use std::{
    collections::VecDeque,
    io::{self, Write},
};
use worth_query_decl::WorthProgram;

// The one fixed HTTP preamble is independent of the stream's frame budget.
enum Packet {
    Head,
    Live(Peer),
    Control,
}

#[derive(Default)]
pub(super) struct Outbound {
    packets: VecDeque<(Bytes, Packet)>,
    encrypted: usize,
    partial: bool,
    pub deadline: Option<i64>,
}

pub(crate) fn after(now: i64, d: std::time::Duration) -> i64 {
    now.saturating_add(i64::try_from(d.as_micros()).unwrap_or(i64::MAX))
}

impl Outbound {
    pub fn queued(&self) -> (usize, usize) {
        self.packets
            .iter()
            .filter(|(_, kind)| !matches!(kind, Packet::Head))
            .fold((0, 0), |(n, len), (data, _)| (n + 1, len + data.len()))
    }

    pub fn live_boundary(&self) -> Option<i64> {
        match self.packets.front()? {
            (_, Packet::Live(owner)) => owner.boundary(),
            _ => None,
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
        reset: Option<(Bytes, Peer)>,
        limits: HttpLimits,
    ) -> Result<(), Error> {
        let fits = |q: &Self, data: &Bytes| {
            let (n, len) = q.queued();
            n < limits.max_queued_frames
                && data.len() <= limits.max_queued_bytes.saturating_sub(len)
        };
        if fits(self, &bytes) {
            let kind = reset.map_or(Packet::Control, |(_, peer)| Packet::Live(peer));
            self.packets.push_back((bytes, kind));
            return Ok(());
        }
        if limits.backpressure == BackpressurePolicy::CoalesceOrReset
            && let Some((reset, peer)) = reset
        {
            self.discard_unstarted();
            if fits(self, &reset) {
                self.packets.push_back((reset, Packet::Live(peer)));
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

    fn advance(&mut self, n: usize) -> Result<(), Error> {
        let (bytes, _) = self.packets.front_mut().ok_or(Error::Transport)?;
        bytes.advance(n);
        self.partial = !bytes.is_empty();
        if !self.partial {
            self.packets.pop_front();
        }
        Ok(())
    }

    fn flush(
        &mut self,
        writer: &mut impl Write,
        tls: &mut Option<Box<Tls>>,
        scratch: &mut [u8],
        now: i64,
        limits: HttpLimits,
        authorized: &dyn Fn(Option<&Peer>) -> bool,
    ) -> Result<(), Error> {
        loop {
            // A data wake schedules another evaluation. Only loss of
            // authority fences output, including pending ciphertext.
            if let Some((_, kind)) = self.packets.front() {
                let owner = match kind {
                    Packet::Live(owner) => Some(owner),
                    Packet::Control | Packet::Head => None,
                };
                if !authorized(owner) {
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
                        self.advance(n)?;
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
                self.advance(n)?;
            } else {
                self.deadline = None;
                self.packets = VecDeque::new();
                return Ok(());
            }
            self.deadline = None;
        }
        self.deadline
            .get_or_insert_with(|| after(now, limits.write_timeout));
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
        now: i64,
        server: &WorthHttpServer<P>,
    ) -> Result<(), Error> {
        while !self.abort {
            let result = self.out.flush(
                writer,
                &mut self.tls,
                scratch,
                now,
                server.limits,
                &|owner| {
                    self.mode
                        .authorized(server, owner.or(self.peer.as_ref()), now)
                },
            );
            if !matches!(result, Err(Error::Unauthorized)) {
                return result;
            }
            // A closing transport can only abort. Never resume a queued
            // answer or append a second close after losing authority.
            if matches!(self.mode, Mode::Closing(_)) {
                self.abort = true;
            } else {
                self.finish(4003, server.limits);
            }
        }
        Ok(())
    }
}
