//! When one connection needs a turn although nothing arrived.
use std::time::Duration;

const KEEPALIVE: Duration = Duration::from_secs(30);

#[derive(Clone, Copy)]
pub(super) struct ConnDeadlines {
    /// The peer must finish sending what it started, or send a request.
    read: Option<i64>,
    /// The peer must accept more of what is queued for it.
    write: Option<i64>,
    /// An idle stream is owed a frame.
    keepalive: Option<i64>,
}

impl ConnDeadlines {
    pub fn new(now: i64, read: Duration) -> Self {
        Self {
            read: Some(after(now, read)),
            write: None,
            keepalive: None,
        }
    }

    pub fn next(&self) -> Option<i64> {
        self.read
            .into_iter()
            .chain(self.write)
            .chain(self.keepalive)
            .min()
    }

    pub fn read_passed(&self, now: i64) -> bool {
        passed(self.read, now)
    }

    pub fn write_passed(&self, now: i64) -> bool {
        passed(self.write, now)
    }

    pub fn keepalive_passed(&self, now: i64) -> bool {
        passed(self.keepalive, now)
    }

    /// The peer has all of `limit` again.
    pub fn restart_read(&mut self, now: i64, limit: Duration) {
        self.read = Some(after(now, limit));
    }

    /// A message has begun. More of it earns no extra time.
    pub fn begin_read(&mut self, now: i64, limit: Duration) {
        self.read.get_or_insert_with(|| after(now, limit));
    }

    /// Nothing is expected from the peer.
    pub fn end_read(&mut self) {
        self.read = None;
    }

    pub fn restart_keepalive(&mut self, now: i64) {
        self.keepalive = Some(after(now, KEEPALIVE));
    }

    /// The connection only has to write out what it holds.
    pub fn close(&mut self) {
        self.read = None;
        self.keepalive = None;
    }

    /// Record one flush: whether bytes moved, and whether any are left.
    pub fn flushed(&mut self, now: i64, limit: Duration, moved: bool, left: bool) {
        if moved || !left {
            self.write = None;
        }
        if left {
            self.write.get_or_insert_with(|| after(now, limit));
        }
    }
}

fn passed(at: Option<i64>, now: i64) -> bool {
    at.is_some_and(|at| now >= at)
}

fn after(now: i64, d: Duration) -> i64 {
    now.saturating_add(i64::try_from(d.as_micros()).unwrap_or(i64::MAX))
}
