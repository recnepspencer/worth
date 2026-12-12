//! Stable positions let an owner unlink its entries from anywhere in a
//! FIFO. Reuse vacancies before growing, including across promotions.

#[derive(Default)]
pub(super) struct Fifo {
    first: Option<usize>,
    last: Option<usize>,
}

struct Link<T> {
    value: T,
    prev: Option<usize>,
    next: Option<usize>,
}

pub(super) struct Arena<T> {
    slots: Vec<Option<Link<T>>>,
    free: Vec<usize>,
}

impl<T> Default for Arena<T> {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            free: Vec::new(),
        }
    }
}

impl<T> Arena<T> {
    pub(super) fn capacity(&self) -> usize {
        self.slots.len()
    }

    pub(super) fn len(&self) -> usize {
        self.slots.len() - self.free.len()
    }

    pub(super) fn get(&self, at: usize) -> Option<&T> {
        Some(&self.slots.get(at)?.as_ref()?.value)
    }

    pub(super) fn first(&self, fifo: &Fifo) -> Option<&T> {
        self.get(fifo.first?)
    }

    fn link(&mut self, at: Option<usize>) -> Option<&mut Link<T>> {
        self.slots.get_mut(at?)?.as_mut()
    }

    pub(super) fn push(&mut self, fifo: &mut Fifo, value: T) -> usize {
        let at = self.free.pop().unwrap_or_else(|| {
            self.slots.push(None);
            self.slots.len() - 1
        });
        self.append(fifo, at, value);
        at
    }

    pub(super) fn transfer(&mut self, from: &mut Fifo, to: &mut Fifo, at: usize) {
        if let Some(value) = self.unlink(from, at) {
            self.append(to, at, value);
        }
    }

    pub(super) fn pop(&mut self, fifo: &mut Fifo) -> Option<T> {
        self.remove(fifo, fifo.first?)
    }

    pub(super) fn remove(&mut self, fifo: &mut Fifo, at: usize) -> Option<T> {
        let value = self.unlink(fifo, at)?;
        self.free.push(at);
        Some(value)
    }

    fn append(&mut self, fifo: &mut Fifo, at: usize, value: T) {
        if let Some(prev) = self.link(fifo.last) {
            prev.next = Some(at);
        } else {
            fifo.first = Some(at);
        }
        if let Some(slot) = self.slots.get_mut(at) {
            *slot = Some(Link {
                value,
                prev: fifo.last,
                next: None,
            });
        }
        fifo.last = Some(at);
    }

    fn unlink(&mut self, fifo: &mut Fifo, at: usize) -> Option<T> {
        let link = self.slots.get_mut(at)?.take()?;
        if let Some(prev) = self.link(link.prev) {
            prev.next = link.next;
        } else {
            fifo.first = link.next;
        }
        if let Some(next) = self.link(link.next) {
            next.prev = link.prev;
        } else {
            fifo.last = link.prev;
        }
        Some(link.value)
    }
}
