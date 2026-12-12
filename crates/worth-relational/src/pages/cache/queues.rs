//! Two resident FIFOs and a key-only history of probation evictions.
//! All three belong to one home. Every operation holds its ledger lock.

use std::sync::{Arc, Mutex};

use super::fifo::{Arena, Fifo};
use super::{lock, Index, PageRef, Sweep};

#[derive(Default)]
pub(super) struct Queues {
    probation: Fifo,
    protected: Fifo,
    residents: Arena<Ticket>,
    held: u64,
    protected_bytes: u64,
    history: Fifo,
    ghosts: Arena<Ghost>,
}

struct Ticket {
    page: PageRef,
    sweep: Sweep,
    bytes: u64,
}

pub(super) struct Position {
    at: usize,
    pub(super) protected: bool,
}

/// One private index per tree supplies the tree identity without a global
/// counter. History never holds the typed tree, its sweep or a decoded node.
pub(super) type History = Arc<Mutex<Index<usize>>>;

struct Ghost {
    page: PageRef,
    owner: History,
}

impl Queues {
    pub(super) fn held(&self) -> u64 {
        self.held
    }

    pub(super) fn victim(&self, budget: u64) -> Option<(PageRef, Sweep)> {
        let ticket = if self.protected_bytes > budget - budget / 4 {
            self.residents.first(&self.protected)
        } else {
            self.residents
                .first(&self.probation)
                .or_else(|| self.residents.first(&self.protected))
        }?;
        Some((ticket.page, ticket.sweep.clone()))
    }

    pub(super) fn push(
        &mut self,
        page: PageRef,
        bytes: u64,
        sweep: Sweep,
        protected: bool,
    ) -> Position {
        let fifo = if protected {
            self.protected_bytes += bytes;
            &mut self.protected
        } else {
            &mut self.probation
        };
        self.held += bytes;
        let at = self.residents.push(fifo, Ticket { page, sweep, bytes });
        Position { at, protected }
    }

    pub(super) fn promote(&mut self, position: &mut Position) {
        if !position.protected
            && let Some(ticket) = self.residents.get(position.at)
        {
            self.protected_bytes += ticket.bytes;
            self.residents
                .transfer(&mut self.probation, &mut self.protected, position.at);
            position.protected = true;
        }
    }

    pub(super) fn remove(&mut self, position: &Position) {
        let fifo = if position.protected {
            &mut self.protected
        } else {
            &mut self.probation
        };
        if let Some(ticket) = self.residents.remove(fifo, position.at) {
            self.held -= ticket.bytes;
            if position.protected {
                self.protected_bytes -= ticket.bytes;
            }
        }
    }

    /// Bound history by the resident arena's high-water mark, even if a
    /// single large admission needs to evict many smaller pages.
    pub(super) fn evict(&mut self, position: &Position, page: PageRef, owner: &History) {
        self.remove(position);
        if position.protected {
            return;
        }
        if self.ghosts.len() == self.residents.capacity()
            && let Some(old) = self.ghosts.pop(&mut self.history)
        {
            lock(&old.owner).remove(old.page);
        }
        let at = self.ghosts.push(
            &mut self.history,
            Ghost {
                page,
                owner: owner.clone(),
            },
        );
        lock(owner).insert(page, at);
    }

    pub(super) fn recall(&mut self, owner: &History, page: PageRef) -> bool {
        let Some(at) = lock(owner).remove(page) else {
            return false;
        };
        self.ghosts.remove(&mut self.history, at);
        true
    }

    pub(super) fn forget(&mut self, owner: &History) {
        lock(owner).for_each(&mut |&at| {
            self.ghosts.remove(&mut self.history, at);
        });
    }
}
