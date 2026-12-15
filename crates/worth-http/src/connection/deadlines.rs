//! When one connection needs a turn although nothing arrived.
use std::time::Duration;
use worth_query_host::Timestamp;

const KEEPALIVE: Duration = Duration::from_secs(30);

#[derive(Clone, Copy)]
pub(super) struct ConnDeadlines {
    /// The peer must finish sending what it started, or send a request.
    read: Option<Timestamp>,
    /// The peer must accept more of what is queued for it.
    write: Option<Timestamp>,
    /// An idle stream is owed a frame.
    keepalive: Option<Timestamp>,
}

impl ConnDeadlines {
    pub fn new(now: Timestamp, read: Duration) -> Self {
        Self {
            read: Some(now.saturating_add_duration(read)),
            write: None,
            keepalive: None,
        }
    }

    pub fn next(&self) -> Option<Timestamp> {
        self.read
            .into_iter()
            .chain(self.write)
            .chain(self.keepalive)
            .min()
    }

    pub fn read_passed(&self, now: Timestamp) -> bool {
        passed(self.read, now)
    }

    pub fn write_passed(&self, now: Timestamp) -> bool {
        passed(self.write, now)
    }

    pub fn keepalive_passed(&self, now: Timestamp) -> bool {
        passed(self.keepalive, now)
    }

    /// The peer has all of `limit` again.
    pub fn restart_read(&mut self, now: Timestamp, limit: Duration) {
        self.read = Some(now.saturating_add_duration(limit));
    }

    /// A message has begun. More of it earns no extra time.
    pub fn begin_read(&mut self, now: Timestamp, limit: Duration) {
        self.read
            .get_or_insert_with(|| now.saturating_add_duration(limit));
    }

    /// Nothing is expected from the peer.
    pub fn end_read(&mut self) {
        self.read = None;
    }

    pub fn restart_keepalive(&mut self, now: Timestamp) {
        self.keepalive = Some(now.saturating_add_duration(KEEPALIVE));
    }

    /// The connection only has to write out what it holds.
    pub fn close(&mut self) {
        self.read = None;
        self.keepalive = None;
    }

    /// Record one flush: whether bytes moved, and whether any are left.
    pub fn flushed(&mut self, now: Timestamp, limit: Duration, moved: bool, left: bool) {
        if moved || !left {
            self.write = None;
        }
        if left {
            self.write
                .get_or_insert_with(|| now.saturating_add_duration(limit));
        }
    }
}

fn passed(at: Option<Timestamp>, now: Timestamp) -> bool {
    at.is_some_and(|at| at.is_expired_at(now))
}
