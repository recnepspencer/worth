//! The reactor owns the session. Operators can cancel admission, wake
//! blocked I/O, and wait for every outstanding transfer to leave.
use super::Digest;
use crate::Error;
use mio::Waker;
use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplicaIssue {
    Disconnected,
    Unauthorized,
    TooLarge,
    ArchiveBehind,
    Reseeding,
    Diverged,
    Storage,
    Invalid,
    Timeout,
    /// The source could not verify its own stored history or objects.
    SourceCorrupt,
    /// Source media was missing or unreadable.
    SourceStorage,
}
impl ReplicaIssue {
    pub(crate) fn source(e: &worth_query_host::Error) -> Self {
        match e.spec().code {
            "STORE_CORRUPT"
            | "STORE_CHUNK_CORRUPT"
            | "STORE_ARCHIVE_DIVERGED"
            | "STORE_FOREIGN_HOME" => Self::SourceCorrupt,
            "STORE_MEDIA" | "STORE_NOT_FOUND" | "STORE_BLOB_MISSING" | "STORE_CRASHED" => {
                Self::SourceStorage
            }
            _ => Self::classify(e),
        }
    }
    pub(crate) fn classify(e: &worth_query_host::Error) -> Self {
        match e.spec().code {
            "STORE_TOO_LARGE" | "STORE_ARCHIVE_LIMIT" => Self::TooLarge,
            "STORE_ARCHIVE_BEHIND" => Self::ArchiveBehind,
            "STORE_ARCHIVE_DIVERGED" => Self::Diverged,
            "STORE_REPLICA_ROLE" => Self::Unauthorized,
            _ if e.spec().kind == worth_query_host::RefusalKind::Authz => Self::Unauthorized,
            _ => Self::Storage,
        }
    }
    pub(crate) fn byte(self) -> u8 {
        match self {
            Self::Disconnected => 0,
            Self::Unauthorized => 1,
            Self::TooLarge => 2,
            Self::ArchiveBehind => 3,
            Self::Reseeding => 4,
            Self::Diverged => 5,
            Self::Storage => 6,
            Self::Invalid => 7,
            Self::Timeout => 8,
            Self::SourceCorrupt => 9,
            Self::SourceStorage => 10,
        }
    }
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, Error> {
        match bytes {
            [0] => Ok(Self::Disconnected),
            [1] => Ok(Self::Unauthorized),
            [2] => Ok(Self::TooLarge),
            [3] => Ok(Self::ArchiveBehind),
            [4] => Ok(Self::Reseeding),
            [5] => Ok(Self::Diverged),
            [6] => Ok(Self::Storage),
            [7] => Ok(Self::Invalid),
            [8] => Ok(Self::Timeout),
            [9] => Ok(Self::SourceCorrupt),
            [10] => Ok(Self::SourceStorage),
            _ => Err(Error::Invalid),
        }
    }
}

// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RegistrationStatus {
    pub connected: bool,
    pub cancelled: bool,
    pub last_issue: Option<ReplicaIssue>,
    pub reseeds: u64,
}
#[derive(Default)]
struct State {
    status: RegistrationStatus,
    active: Option<Digest>,
    holders: usize,
    preparing: bool,
    wake: Option<Arc<Waker>>,
}
#[derive(Clone, Default)]
pub struct ReplicaRegistration(Arc<(Mutex<State>, Condvar)>);
impl ReplicaRegistration {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0 .0.lock().unwrap_or_else(PoisonError::into_inner)
    }
    pub fn status(&self) -> RegistrationStatus {
        self.lock().status
    }
    pub fn cancel(&self) -> Result<(), Error> {
        let mut state = self.lock();
        state.status.cancelled = true;
        if let Some(wake) = &state.wake {
            wake.wake().map_err(|_| Error::Transport)?;
        }
        Ok(())
    }
    /// Cancel and wait up to the supplied bound. Drive manual clients
    /// from another thread, or drop them before waiting.
    pub fn drain(&self, bound: Duration) -> Result<bool, Error> {
        self.cancel()?;
        let (state, _) = self
            .0
             .1
            .wait_timeout_while(self.lock(), bound, |s| s.holders > 0)
            .map_err(|_| Error::Transport)?;
        Ok(state.holders == 0)
    }
    pub(crate) fn wake_with(&self, waker: Arc<Waker>) {
        self.lock().wake = Some(waker);
    }
    pub(crate) fn hold(&self) -> Result<Session, Error> {
        let mut state = self.lock();
        if state.status.cancelled {
            return Err(Error::Draining);
        }
        state.holders += 1;
        Ok(Session {
            registration: self.clone(),
            id: None,
        })
    }
    // A dropped connection cannot leave an unbounded queue of builders.
    pub(crate) fn prepare(&self) -> Result<Option<Preparation>, Error> {
        let session = self.hold()?;
        let mut state = self.lock();
        if state.preparing {
            return Ok(None);
        }
        state.preparing = true;
        Ok(Some(Preparation(session)))
    }
    pub(crate) fn issue(&self, issue: ReplicaIssue) {
        let mut state = self.lock();
        state.status.last_issue = Some(issue);
        if issue == ReplicaIssue::Reseeding {
            state.status.reseeds = state.status.reseeds.saturating_add(1);
        }
    }
}
pub(crate) struct Session {
    pub registration: ReplicaRegistration,
    id: Option<Digest>,
}
impl Session {
    pub fn connected(&mut self, id: Digest) {
        self.id = Some(id);
        let mut state = self.registration.lock();
        state.active = Some(id);
        state.status.connected = true;
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        let mut state = self.registration.lock();
        if self.id.is_some() && state.active == self.id {
            state.active = None;
            state.status.connected = false;
            state
                .status
                .last_issue
                .get_or_insert(ReplicaIssue::Disconnected);
        }
        state.holders -= 1;
        self.registration.0 .1.notify_all();
    }
}

pub(crate) struct Preparation(Session);
impl Drop for Preparation {
    fn drop(&mut self) {
        let mut state = self.0.registration.lock();
        state.preparing = false;
        if let Some(w) = &state.wake {
            drop(w.wake());
        }
    }
}
