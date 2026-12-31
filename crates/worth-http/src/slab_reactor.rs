//! Shared readiness, connection generations and scratch space for both edge protocols.
mod network;
use crate::Error;
use mio::{Poll, Token, Waker};
use slab::Slab;
use std::{sync::Arc, time::Duration};
use worth_query_decl::Timestamp;

const WAKE: Token = Token(usize::MAX);
const LISTENER: Token = Token(usize::MAX - 1);
const SCRATCH: usize = 16384;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ConnectionId {
    index: usize,
    generation: u64,
}

/// Outstanding application records, excluding transport preambles.
// v2-guard: plain-data
#[derive(Default)]
pub struct RecordStats {
    pub frames: usize,
    pub bytes: usize,
}
impl FromIterator<usize> for RecordStats {
    fn from_iter<T: IntoIterator<Item = usize>>(lengths: T) -> Self {
        let mut stats = Self::default();
        for length in lengths {
            stats.frames += 1;
            stats.bytes += length;
        }
        stats
    }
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
    /// A bounded turn yielded work that needs another step before blocking.
    pub needs_step: bool,
    pub closed: bool,
}

struct Entry<C> {
    generation: u64,
    conn: C,
    socket: Option<mio::net::TcpStream>,
}

pub struct SlabReactor<C> {
    poll: Poll,
    waker: Arc<Waker>,
    connections: Slab<Entry<C>>,
    accept_after: Option<Timestamp>,
    generation: u64,
    scratch: Box<[u8; SCRATCH * 2]>,
}

impl<C> SlabReactor<C> {
    pub fn new() -> Result<Self, Error> {
        let poll = Poll::new().map_err(|_| Error::Transport)?;
        let waker = Arc::new(Waker::new(poll.registry(), WAKE).map_err(|_| Error::Transport)?);
        Ok(Self {
            poll,
            waker,
            connections: Slab::new(),
            accept_after: None,
            generation: 0,
            scratch: Box::new([0; SCRATCH * 2]),
        })
    }
    pub fn waker(&self) -> &Arc<Waker> {
        &self.waker
    }
    pub fn len(&self) -> usize {
        self.connections.len()
    }
    pub fn is_empty(&self) -> bool {
        self.connections.is_empty()
    }
    pub fn insert(&mut self, conn: C) -> Result<ConnectionId, Error> {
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
        std::mem::size_of::<Entry<C>>()
    }

    pub fn entries(&self) -> impl Iterator<Item = (ConnectionId, &C)> {
        self.connections.iter().map(|(index, e)| {
            (
                ConnectionId {
                    index,
                    generation: e.generation,
                },
                &e.conn,
            )
        })
    }
    pub fn get_mut(&mut self, id: ConnectionId) -> Result<&mut C, Error> {
        self.connections
            .get_mut(id.index)
            .filter(|e| e.generation == id.generation)
            .map(|e| &mut e.conn)
            .ok_or(Error::Missing)
    }
    pub fn next_timeout(
        &self,
        now: Timestamp,
        deadline: impl Fn(&C) -> Option<Timestamp>,
    ) -> Option<Duration> {
        self.entries()
            .filter_map(|(_, c)| deadline(c))
            .chain(self.accept_after)
            .min()
            .map(|at| at.remaining_at(now))
    }
    pub fn wait(&mut self, timeout: Option<Duration>) -> Result<bool, Error> {
        let mut events = mio::Events::with_capacity(8);
        self.poll
            .poll(&mut events, timeout)
            .map_err(|_| Error::Transport)?;
        Ok(events.iter().any(|e| e.token() == WAKE))
    }
    pub fn step<E: From<Error>>(
        &mut self,
        id: ConnectionId,
        drive: impl FnOnce(&mut C, &Arc<Waker>, &mut [u8]) -> Result<Progress, E>,
    ) -> Result<Progress, E> {
        let entry = self
            .connections
            .get_mut(id.index)
            .filter(|e| e.generation == id.generation)
            .ok_or(Error::Missing)?;
        let result = drive(&mut entry.conn, &self.waker, self.scratch.as_mut());
        if result.as_ref().ok().is_none_or(|p| p.closed) {
            self.disconnect(id);
        }
        result
    }
}
