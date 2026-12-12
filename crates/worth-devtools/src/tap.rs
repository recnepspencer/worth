//! The transaction tap: the commits a home published and, when configured,
//! the refusals of the writes routed through it, with the clock time each
//! routed write took. It is read only through a session, which discloses
//! each commit through its own journal read (S8) and each refusal only to
//! the viewer that met it. Commits are kept apart per branch and refusals
//! per viewer, so what a session may not see neither evicts what it may
//! nor leaves a count, a position or a cost behind.

use std::collections::{BTreeMap, VecDeque};
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, Weak};
use std::thread::{self, ThreadId};

use worth_query_host::{
    BranchId, CommitId, EntityId, Error as HostError, Home, Session, Timestamp, TransactionEvent,
    TransactionKind, TransactionWatch,
};

use crate::error::Error;
use crate::field::FieldCell;
use crate::refusal::refusal_code;
use crate::viewer::{Bell, Viewer};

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
    /// Shows a session its newest 256 entries, commits only.
    pub const fn new() -> Self {
        Self {
            capacity: DEFAULT_CAPACITY,
            refusals: false,
        }
    }

    /// Shows a session at most `capacity` entries, the newest it may see.
    /// The tap keeps as many commits of each branch, and as many refusals
    /// of each viewer, as were tapped.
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

/// What a tapped transaction did.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TapOutcome {
    /// A commit or branch movement landed.
    Committed {
        kind: TransactionKind,
        commit: CommitId,
    },
    /// The write was refused; `code` is stable, `message` is what the
    /// refused principal was told.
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
    /// Home-clock microseconds this entry took of the write routed through
    /// [`TransactionTap::run`] that made it: since the write began, or
    /// since the commit it landed before. `None` for any other commit.
    pub elapsed_micros: Option<u64>,
}

/// One landed commit, undisclosed.
#[derive(Clone, Copy)]
struct Landed {
    kind: TransactionKind,
    commit: CommitId,
    elapsed: Option<u64>,
}

/// Entries of one branch or one viewer, oldest first, each with the
/// tap-wide sequence that orders it among the others. The sequence counts
/// undisclosed entries, so no view carries it.
type Lane<T> = VecDeque<(u64, T)>;

/// A routed write under way.
struct Running {
    id: u64,
    thread: ThreadId,
    principal: EntityId,
    /// When it began, or last landed a commit.
    since: Option<Timestamp>,
}

/// A dock following one viewer: told of each refusal that viewer meets,
/// which no commit wake would announce.
pub(crate) struct Watcher {
    pub(crate) viewer: Viewer,
    pub(crate) bell: Weak<Bell>,
}

struct TapState {
    config: TransactionTapConfig,
    feed: Option<TransactionWatch>,
    next: u64,
    landed: BTreeMap<BranchId, Lane<Landed>>,
    refused: BTreeMap<Viewer, Lane<TapView>>,
    running: Vec<Running>,
    watcher: Option<Watcher>,
}

impl TapState {
    fn take_next(&mut self) -> u64 {
        let next = self.next;
        self.next += 1;
        next
    }

    /// Keeps a published commit, with its share of the write it landed in.
    fn land(&mut self, event: &TransactionEvent) {
        let thread = thread::current().id();
        let mut elapsed = None;
        // Newest first: a write routed within another is the one to credit.
        for running in self.running.iter_mut().rev() {
            if running.thread == thread && Some(running.principal) == event.actor {
                elapsed = elapsed.or_else(|| micros(running.since, event.at));
                running.since = event.at;
            }
        }
        // A movement that made no commit has no journal entry to disclose.
        let Some(commit) = event.commit else {
            return;
        };
        let (seq, capacity) = (self.take_next(), self.config.capacity());
        let landed = Landed {
            kind: event.kind,
            commit,
            elapsed,
        };
        push(
            self.landed.entry(event.branch).or_default(),
            (seq, landed),
            capacity,
        );
    }
}

fn push<T>(lane: &mut Lane<T>, entry: (u64, T), capacity: usize) {
    if lane.len() >= capacity {
        lane.pop_front();
    }
    lane.push_back(entry);
}

/// The microseconds from `since` to `at`, if the clock answered for both.
fn micros(since: Option<Timestamp>, at: Option<Timestamp>) -> Option<u64> {
    let (since, at) = since.zip(at)?;
    let elapsed = at.unix_micros().saturating_sub(since.unix_micros());
    Some(u64::try_from(elapsed).unwrap_or(0))
}

/// A shareable tap on one home: clone it into the code that writes, and
/// read it through the inspecting session.
pub struct TransactionTap<P> {
    home: Home<P>,
    state: Arc<Mutex<TapState>>,
}

impl<P> Clone for TransactionTap<P> {
    fn clone(&self) -> Self {
        Self {
            home: self.home.clone(),
            state: self.state.clone(),
        }
    }
}

impl<P> TransactionTap<P> {
    /// Taps every transaction `home` publishes from now on.
    pub fn open(home: &Home<P>, config: TransactionTapConfig) -> Result<Self, Error> {
        let state = Arc::new(Mutex::new(TapState {
            config,
            feed: None,
            next: 0,
            landed: BTreeMap::new(),
            refused: BTreeMap::new(),
            running: Vec::new(),
            watcher: None,
        }));
        // Weak: the state holds the watch, so the last tap to go ends it.
        let sink = Arc::downgrade(&state);
        let feed = home.diagnostics().on_transaction(move |event| {
            if let Some(state) = sink.upgrade()
                && let Ok(mut state) = state.lock()
            {
                state.land(event);
            }
        })?;
        state.lock()?.feed = Some(feed);
        Ok(Self {
            home: home.clone(),
            state,
        })
    }

    pub fn config(&self) -> Result<TransactionTapConfig, Error> {
        Ok(self.state.lock()?.config)
    }

    /// Replaces the dock told of its viewer's refusals.
    pub(crate) fn watch(&self, watcher: Watcher) -> Result<(), Error> {
        self.state.lock()?.watcher = Some(watcher);
        Ok(())
    }

    /// Runs `write` on `session`, recording on each commit it lands from
    /// this thread the time that commit took, and its refusal when the tap
    /// records refusals. The result is `write`'s own, untouched.
    pub fn run<T>(
        &self,
        session: &Session<P>,
        label: &str,
        write: impl FnOnce(&Session<P>) -> Result<T, HostError>,
    ) -> Result<T, HostError> {
        let viewer = Viewer::of(session).ok();
        let routed = self.begin(session.principal());
        let result = write(session);
        let end = self.home.clock().ok();
        let elapsed = routed.and_then(|routed| routed.finish(end));
        if let (Err(error), Some(viewer)) = (&result, viewer) {
            self.refuse(
                viewer,
                TapView {
                    branch: viewer.branch,
                    outcome: TapOutcome::Refused {
                        code: refusal_code(error),
                        message: error.to_string(),
                    },
                    at: end,
                    summary: FieldCell::Present(label.to_owned()),
                    actor: FieldCell::Present(viewer.principal.to_string()),
                    elapsed_micros: elapsed,
                },
            );
        }
        result
    }

    fn begin(&self, principal: EntityId) -> Option<Routed> {
        let since = self.home.clock().ok();
        let mut state = self.state.lock().ok()?;
        let id = state.take_next();
        state.running.push(Running {
            id,
            thread: thread::current().id(),
            principal,
            since,
        });
        drop(state);
        Some(Routed {
            state: self.state.clone(),
            id,
        })
    }

    /// Keeps `viewer`'s refusal and tells the dock following it.
    fn refuse(&self, viewer: Viewer, view: TapView) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        if !state.config.records_refusals() {
            return;
        }
        let (seq, capacity) = (state.take_next(), state.config.capacity());
        push(
            state.refused.entry(viewer).or_default(),
            (seq, view),
            capacity,
        );
        let bell = (state.watcher.as_ref())
            .filter(|watcher| watcher.viewer == viewer)
            .and_then(|watcher| watcher.bell.upgrade());
        drop(state);
        if let Some(bell) = bell {
            bell.ring();
        }
    }

    /// The newest tapped transactions `session` may observe, oldest first:
    /// commits on its branch whose journal entry it may read, and the
    /// refusals its principal met there acting for its purpose.
    pub fn disclosed(&self, session: &Session<P>) -> Result<Vec<TapView>, Error> {
        let viewer = Viewer::of(session)?;
        let (capacity, landed, refused) = {
            let state = self.state.lock()?;
            let landed = state.landed.get(&viewer.branch).cloned();
            let refused = state.refused.get(&viewer).cloned();
            (state.config.capacity(), landed, refused)
        };
        let mut entries: Vec<_> = refused.unwrap_or_default().into();
        for (seq, landed) in landed.unwrap_or_default() {
            if let Some(view) = disclose(session, viewer.branch, landed)? {
                entries.push((seq, view));
            }
        }
        entries.sort_by_key(|(seq, _)| *seq);
        let older = entries.len().saturating_sub(capacity);
        Ok((entries.into_iter().skip(older))
            .map(|(_, view)| view)
            .collect())
    }
}

/// One routed write; dropped, even by a panic, it is no longer credited.
struct Routed {
    state: Arc<Mutex<TapState>>,
    id: u64,
}

impl Routed {
    /// The time since the write began or last landed a commit.
    fn finish(self, end: Option<Timestamp>) -> Option<u64> {
        let state = self.state.lock().ok()?;
        let running = state.running.iter().find(|running| running.id == self.id)?;
        micros(running.since, end)
    }
}

impl Drop for Routed {
    fn drop(&mut self) {
        if let Ok(mut state) = self.state.lock() {
            state.running.retain(|running| running.id != self.id);
        }
    }
}

fn disclose<P>(
    session: &Session<P>,
    branch: BranchId,
    landed: Landed,
) -> Result<Option<TapView>, Error> {
    let Landed {
        kind,
        commit,
        elapsed,
    } = landed;
    let record = session.commit_info(commit)?;
    Ok(record.map(|record| TapView {
        branch,
        outcome: TapOutcome::Committed { kind, commit },
        at: Some(record.timestamp()),
        summary: FieldCell::summary(record.summary()),
        actor: FieldCell::of(Some(record.actor())),
        elapsed_micros: elapsed,
    }))
}
