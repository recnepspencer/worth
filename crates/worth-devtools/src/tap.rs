//! The transaction tap: a bounded ring of the commits a home published
//! and, when configured, the refusals of the writes routed through it,
//! with the clock time and media work each write took. The ring holds raw
//! events; it is read only through a session, which discloses each commit
//! through its own journal read (S8) and each refusal only to the
//! principal that met it, on the branch it met it. A disclosed entry
//! carries nothing home-wide (no tap counter, no WAL position) from which
//! the number of undisclosed entries between two disclosed ones could be
//! read.

use std::collections::VecDeque;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};

use worth_query_decl::{EntityId, Timestamp};
use worth_query_host::{BranchId, CommitId, Error as HostError, Home, Session};
use worth_query_ops::{
    MediaCounterSnapshot, OpsHome, OpsSessionExt, TransactionEvent, TransactionFeed,
    TransactionKind,
};

use crate::error::Error;
use crate::field::FieldCell;

const DEFAULT_CAPACITY: NonZeroUsize = match NonZeroUsize::new(256) {
    Some(capacity) => capacity,
    None => NonZeroUsize::MIN,
};

/// How a tap records.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TransactionTapConfig {
    capacity: NonZeroUsize,
    refusals: bool,
}

impl Default for TransactionTapConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl TransactionTapConfig {
    /// A ring of 256 entries that records commits only.
    pub const fn new() -> Self {
        Self {
            capacity: DEFAULT_CAPACITY,
            refusals: false,
        }
    }

    /// Keeps at most `capacity` entries, dropping the oldest first.
    pub const fn with_capacity(mut self, capacity: NonZeroUsize) -> Self {
        self.capacity = capacity;
        self
    }

    /// Also records every refusal of a write routed through
    /// [`TransactionTap::run`].
    pub const fn with_refusals(mut self) -> Self {
        self.refusals = true;
        self
    }

    pub const fn capacity(&self) -> usize {
        self.capacity.get()
    }

    pub const fn records_refusals(&self) -> bool {
        self.refusals
    }
}

/// The clock time and media work one routed write took.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WorkMetrics {
    /// Home-clock microseconds from start to finish.
    pub elapsed_micros: u64,
    /// Media reads, writes and syncs the write caused.
    pub media: MediaCounterSnapshot,
}

/// What a tapped transaction did.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TapOutcome {
    /// A commit or branch movement landed.
    Committed {
        kind: TransactionKind,
        commit: CommitId,
    },
    /// The write was refused; `code` is its [`HostError::spec`] code,
    /// `message` what the refused principal was told.
    Refused { code: &'static str, message: String },
}

/// One tapped transaction as a session may observe it.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TapView {
    pub branch: BranchId,
    pub outcome: TapOutcome,
    /// When the commit was journaled, or the refusal returned.
    pub at: Option<Timestamp>,
    /// The commit's summary, or a refused write's label.
    pub summary: FieldCell,
    /// The committing principal; withheld without `ReadSensitive`.
    pub actor: FieldCell,
    /// Present for writes routed through [`TransactionTap::run`].
    pub work: Option<WorkMetrics>,
}

#[derive(Clone)]
enum Captured {
    Commit {
        event: TransactionEvent,
        work: Option<WorkMetrics>,
    },
    Refusal {
        principal: EntityId,
        branch: BranchId,
        label: String,
        code: &'static str,
        message: String,
        at: Option<Timestamp>,
        work: WorkMetrics,
    },
}

/// Where a routed write began.
struct Started {
    principal: EntityId,
    branch: Option<BranchId>,
    media: MediaCounterSnapshot,
    at: Option<Timestamp>,
}

/// A dock following one principal on one branch: told of each refusal
/// that principal meets there, which no commit wake would announce.
pub(crate) struct Watcher {
    pub(crate) viewer: (EntityId, BranchId),
    pub(crate) changes: std::sync::Weak<worth_signal::SharedWindow<()>>,
}

struct TapState {
    config: TransactionTapConfig,
    feed: TransactionFeed,
    entries: VecDeque<Captured>,
    /// Events the home's window evicted before the tap read them.
    missed: u64,
    watcher: Option<Watcher>,
}

impl TapState {
    fn push(&mut self, captured: Captured) {
        if self.entries.len() >= self.config.capacity() {
            self.entries.pop_front();
        }
        self.entries.push_back(captured);
    }

    /// Moves every published event into the ring; returns how many.
    fn drain(&mut self) -> Result<usize, Error> {
        match self.feed.poll()? {
            Ok(events) => {
                let count = events.len();
                for event in events {
                    self.push(Captured::Commit { event, work: None });
                }
                Ok(count)
            }
            Err(missed) => {
                self.missed += missed;
                Ok(0)
            }
        }
    }
}

/// A shareable tap on one home: clone it into the code that writes, and
/// read it through the inspecting session.
pub struct TransactionTap<P: worth_query_decl::lowering::ProgramScope> {
    home: Home<P>,
    state: Arc<Mutex<TapState>>,
}

impl<P: worth_query_decl::lowering::ProgramScope> Clone for TransactionTap<P> {
    fn clone(&self) -> Self {
        Self {
            home: self.home.clone(),
            state: self.state.clone(),
        }
    }
}

impl<P: worth_query_decl::lowering::ProgramScope> TransactionTap<P> {
    /// Taps every transaction `home` publishes from now on.
    pub fn open(home: &Home<P>, config: TransactionTapConfig) -> Result<Self, Error>
    where
        P: worth_query_decl::WorthProgram,
    {
        let feed = OpsHome::new(home).diagnostics().subscribe_transactions()?;
        let state = TapState {
            config,
            feed,
            entries: VecDeque::new(),
            missed: 0,
            watcher: None,
        };
        Ok(Self {
            home: home.clone(),
            state: Arc::new(Mutex::new(state)),
        })
    }

    pub fn config(&self) -> Result<TransactionTapConfig, Error> {
        Ok(self.state.lock()?.config)
    }

    /// Replaces the dock told of its viewer's refusals.
    pub(crate) fn watch(&self, watcher: Option<Watcher>) -> Result<(), Error> {
        self.state.lock()?.watcher = watcher;
        Ok(())
    }

    /// Runs `write` on `session`, recording the time and media work it took
    /// on the commits it landed, and its refusal when the tap records
    /// refusals. The result is `write`'s own, untouched.
    pub fn run<T>(
        &self,
        session: &Session<P>,
        label: &str,
        write: impl FnOnce(&Session<P>) -> Result<T, HostError>,
    ) -> Result<T, HostError> {
        let started = Started {
            principal: session.principal(),
            branch: session.current_branch().ok(),
            media: OpsHome::new(&self.home).media_counters(),
            at: self.home.clock().ok(),
        };
        let result = write(session);
        self.finish(started, label, result.as_ref().err());
        result
    }

    /// Records what the write that began at `started` did.
    fn finish(&self, started: Started, label: &str, refusal: Option<&HostError>) {
        let end = self.home.clock().ok();
        let elapsed = (started.at.zip(end)).map_or(0, |(start, end)| {
            end.unix_micros().saturating_sub(start.unix_micros())
        });
        let work = WorkMetrics {
            elapsed_micros: u64::try_from(elapsed).unwrap_or(0),
            media: OpsHome::new(&self.home)
                .media_counters()
                .since(&started.media),
        };
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        let landed = state.drain().unwrap_or(0);
        let refused = match (refusal, started.branch) {
            (None, _) => {
                attach(&mut state, landed, started.principal, work);
                return;
            }
            (Some(error), Some(branch)) if state.config.records_refusals() => (error, branch),
            (Some(_), Some(_) | None) => return,
        };
        let (error, branch) = refused;
        state.push(Captured::Refusal {
            principal: started.principal,
            branch,
            label: label.to_owned(),
            code: error.spec().code,
            message: error.to_string(),
            at: end,
            work,
        });
        let notify = (state.watcher.as_ref())
            .filter(|watcher| watcher.viewer == (started.principal, branch))
            .and_then(|watcher| watcher.changes.upgrade());
        drop(state);
        if let Some(changes) = notify {
            changes.publish(()).notify();
        }
    }

    /// The tapped transactions `session` may observe, oldest first: commits
    /// on its branch whose journal entry it may read, and its principal's
    /// own refusals. Every other entry stays undisclosed.
    pub fn disclosed(&self, session: &Session<P>) -> Result<Vec<TapView>, Error> {
        let entries: Vec<Captured> = {
            let mut state = self.state.lock()?;
            state.drain()?;
            state.entries.iter().cloned().collect()
        };
        let (principal, branch) = (session.principal(), session.current_branch()?);
        let mut views = Vec::new();
        for captured in entries {
            if let Some(view) = disclose(session, (principal, branch), captured)? {
                views.push(view);
            }
        }
        Ok(views)
    }

    /// How many published events the home's bounded window dropped before
    /// the tap read them.
    pub fn missed(&self) -> Result<u64, Error> {
        Ok(self.state.lock()?.missed)
    }
}

/// Gives the last of the `landed` newest commits by `principal` the work
/// of the write that landed it.
fn attach(state: &mut TapState, landed: usize, principal: EntityId, metrics: WorkMetrics) {
    let newest = state.entries.iter_mut().rev().take(landed);
    for captured in newest {
        if let Captured::Commit { event, work } = captured
            && event.actor == Some(principal)
        {
            *work = Some(metrics);
            return;
        }
    }
}

fn disclose<P: worth_query_decl::lowering::ProgramScope>(
    session: &Session<P>,
    (principal, branch): (EntityId, BranchId),
    captured: Captured,
) -> Result<Option<TapView>, Error> {
    Ok(match captured {
        Captured::Commit { event, work } => {
            let Some(commit) = event.commit.filter(|_| event.branch == branch) else {
                return Ok(None);
            };
            let Some(record) = session.commit_info(commit)? else {
                return Ok(None);
            };
            Some(TapView {
                branch,
                outcome: TapOutcome::Committed {
                    kind: event.kind,
                    commit,
                },
                at: Some(record.timestamp()),
                summary: FieldCell::summary(record.summary()),
                actor: FieldCell::of(Some(record.actor())),
                work,
            })
        }
        Captured::Refusal {
            principal: refused,
            branch: on,
            label,
            code,
            message,
            at,
            work,
        } => (refused == principal && on == branch).then(|| TapView {
            branch,
            outcome: TapOutcome::Refused { code, message },
            at,
            summary: FieldCell::Present(label),
            actor: FieldCell::Present(refused.diagnostic()),
            work: Some(work),
        }),
    })
}
