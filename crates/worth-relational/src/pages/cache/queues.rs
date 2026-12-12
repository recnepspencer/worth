//! Stable positions let a tree disappearing from the middle of either
//! FIFO unlink exactly its own pages. Vacancies are reused before growth,
//! so the arena's high-water mark is at most one slot per resident page.

use super::{PageRef, Sweep};

#[derive(Default)]
pub(super) struct Queues {
    probation: Fifo,
    protected: Fifo,
    slots: Vec<Option<Ticket>>,
    free: Vec<usize>,
}

#[derive(Default)]
struct Fifo {
    first: Option<usize>,
    last: Option<usize>,
    bytes: u64,
}

struct Ticket {
    page: PageRef,
    sweep: Sweep,
    bytes: u64,
    protected: bool,
    prev: Option<usize>,
    next: Option<usize>,
}

impl Queues {
    pub(super) fn held(&self) -> u64 {
        self.probation.bytes + self.protected.bytes
    }

    pub(super) fn victim(&self, budget: u64) -> Option<(PageRef, Sweep)> {
        let first = if self.protected.bytes > budget - budget / 4 {
            self.protected.first
        } else {
            self.probation.first.or(self.protected.first)
        };
        let ticket = self.slots.get(first?)?.as_ref()?;
        Some((ticket.page, ticket.sweep.clone()))
    }

    pub(super) fn push(&mut self, page: PageRef, bytes: u64, sweep: Sweep) -> usize {
        let at = self.free.pop().unwrap_or_else(|| {
            self.slots.push(None);
            self.slots.len() - 1
        });
        self.probation.append(
            &mut self.slots,
            at,
            Ticket {
                page,
                sweep,
                bytes,
                protected: false,
                prev: None,
                next: None,
            },
        );
        at
    }

    /// A page can move from probation to protected only once per admission.
    pub(super) fn promote(&mut self, at: usize) {
        let Some(mut ticket) = self.probation.unlink(&mut self.slots, at) else {
            return;
        };
        ticket.protected = true;
        self.protected.append(&mut self.slots, at, ticket);
    }

    pub(super) fn remove(&mut self, at: usize) {
        let Some(ticket) = self.slots.get(at).and_then(Option::as_ref) else {
            return;
        };
        let fifo = if ticket.protected {
            &mut self.protected
        } else {
            &mut self.probation
        };
        fifo.unlink(&mut self.slots, at);
        self.free.push(at);
    }
}

impl Fifo {
    fn append(&mut self, slots: &mut [Option<Ticket>], at: usize, mut ticket: Ticket) {
        ticket.prev = self.last;
        ticket.next = None;
        if let Some(prev) = self
            .last
            .and_then(|i| slots.get_mut(i))
            .and_then(Option::as_mut)
        {
            prev.next = Some(at);
        } else {
            self.first = Some(at);
        }
        self.last = Some(at);
        self.bytes += ticket.bytes;
        if let Some(slot) = slots.get_mut(at) {
            *slot = Some(ticket);
        }
    }

    fn unlink(&mut self, slots: &mut [Option<Ticket>], at: usize) -> Option<Ticket> {
        let ticket = slots.get_mut(at)?.take()?;
        if let Some(prev) = ticket
            .prev
            .and_then(|i| slots.get_mut(i))
            .and_then(Option::as_mut)
        {
            prev.next = ticket.next;
        } else {
            self.first = ticket.next;
        }
        if let Some(next) = ticket
            .next
            .and_then(|i| slots.get_mut(i))
            .and_then(Option::as_mut)
        {
            next.prev = ticket.prev;
        } else {
            self.last = ticket.prev;
        }
        self.bytes -= ticket.bytes;
        Some(ticket)
    }
}
