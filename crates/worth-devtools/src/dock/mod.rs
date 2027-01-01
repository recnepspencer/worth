//! The governed dock follows one session's branch, visible changes,
//! refusal stream and grant boundaries. A refresh with no invalidation
//! reads no rows or history. All disclosure goes through the session.

mod html;
mod model;

use std::collections::{BTreeMap, VecDeque};
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use worth_query_decl::{EntityId, PurposeId, Timestamp};
use worth_query_host::{BranchId, ChangeKind, CommitId, Frame, Home, RowChange, Session};
use worth_query_ops::{Changes, InspectionRevision, OpsHome, OpsSessionExt};
use worth_signal::{DeliveryCursor, SharedWindow};

pub use model::{BranchView, CommitView, DockModel, HealthView, InspectorView, LineView};

use crate::error::Error;
use crate::field::{FieldCell, RowView};
use crate::tap::{TransactionTap, TransactionTapConfig, Watcher};

/// Diagnostics retained by a dock, independently of engine history.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DockPolicy {
    pub tap: TransactionTapConfig,
    pub history_depth: NonZeroUsize,
    pub changes: NonZeroUsize,
    pub inspected_rows: NonZeroUsize,
}

impl Default for DockPolicy {
    fn default() -> Self {
        Self {
            tap: TransactionTapConfig::default(),
            history_depth: NonZeroUsize::MIN.saturating_add(31),
            changes: NonZeroUsize::MIN.saturating_add(255),
            inspected_rows: NonZeroUsize::MIN.saturating_add(255),
        }
    }
}

impl From<TransactionTapConfig> for DockPolicy {
    fn from(tap: TransactionTapConfig) -> Self {
        Self {
            tap,
            ..Self::default()
        }
    }
}

/// A docked inspector over one home, following one session at a time.
pub struct DevToolsDock<P: worth_query_decl::lowering::ProgramScope> {
    home: Home<P>,
    policy: DockPolicy,
    tap: TransactionTap<P>,
    input: Arc<SharedWindow<()>>,
    refreshes: DeliveryCursor<()>,
    reload: AtomicBool,
    moves: Option<DeliveryCursor<BranchId>>,
    revision: Option<InspectionRevision>,
    purpose: Option<PurposeId>,
    stream: Option<Changes>,
    /// The principal and branch the dock's state was disclosed to.
    viewer: Option<(EntityId, BranchId)>,
    changes: VecDeque<RowChange>,
    lagged: u64,
    rows: BTreeMap<EntityId, RowView>,
    model: DockModel,
}

impl<P: worth_query_decl::WorthProgram> DevToolsDock<P> {
    /// Docks on `home`, tapping its transactions under `config`. `wake` is
    /// called whenever the inspected session can observe a new commit, and
    /// when a write its principal routed through the tap on its branch is
    /// refused; it should only schedule a repaint that calls
    /// [`Self::refresh`].
    pub fn attach(
        home: &Home<P>,
        config: impl Into<DockPolicy>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, Error> {
        let policy = config.into();
        let input = Arc::new(SharedWindow::new(NonZeroUsize::MIN));
        let refreshes = input.cursor();
        refreshes.listen(wake).map_err(|_| Error::Poisoned)?;
        Ok(Self {
            home: home.clone(),
            policy,
            tap: TransactionTap::open(home, policy.tap)?,
            input,
            refreshes,
            reload: AtomicBool::new(false),
            moves: None,
            revision: None,
            purpose: None,
            stream: None,
            viewer: None,
            changes: VecDeque::new(),
            lagged: 0,
            rows: BTreeMap::new(),
            model: DockModel::default(),
        })
    }

    /// The dock's tap: clone it into the code that writes, and route each
    /// write through [`TransactionTap::run`] to see its timing and refusal.
    pub fn tap(&self) -> &TransactionTap<P> {
        &self.tap
    }

    /// Brings the model up to date with what `session` may observe, and
    /// says whether it read anything. Without a wake since the last refresh
    /// (and with the same principal on the same branch) it reads nothing.
    /// A new principal or branch drops everything disclosed to the old one.
    pub fn refresh(&mut self, session: &Session<P>) -> Result<bool, Error> {
        let result = self.refresh_view(session);
        if let Err(error) = &result {
            self.clear();
            if let Error::Host(host) = error {
                if host.is_fatal()
                    || matches!(host.code(), "HOST_FOREIGN_VIEW" | "HOST_LIVE_CLOSED")
                    || host.spec().kind == worth_query_host::RefusalKind::Authz
                {
                    self.detach();
                } else {
                    self.invalidate();
                    if host.code() == "HOST_SNAPSHOT_STALE" {
                        // The reload flag owns the retry. Rearm before notifying
                        // so the next visible commit can also wake the UI.
                        let wake = self.input.publish(());
                        self.refreshes.changed().map_err(|_| Error::Poisoned)?;
                        wake.notify();
                    }
                }
            }
        }
        result
    }

    /// The UI arms this deadline alongside its repaint callback.
    pub fn next_wake(&self) -> Option<Timestamp> {
        self.revision.as_ref().and_then(|at| at.until)
    }

    fn refresh_view(&mut self, session: &Session<P>) -> Result<bool, Error> {
        let viewer = (session.principal(), session.current_branch()?);
        let switched = self.viewer != Some(viewer)
            || self.purpose != session.purpose()
            || !self
                .moves
                .as_ref()
                .is_some_and(|moves| session.follows(moves));
        if switched {
            self.follow(session, viewer)?;
        }
        let reload = self.reload.swap(false, Ordering::AcqRel);
        let changed = self.refreshes.changed().map_err(|_| Error::Poisoned)?;
        if let Some(moves) = &self.moves {
            moves.changed().map_err(|_| Error::Poisoned)?;
        }
        if !switched
            && !changed
            && !reload
            && let Some(saved) = &self.revision
            && (saved.until.is_none() || !saved.elapsed(self.home.clock()?))
        {
            return Ok(false);
        }
        let basis = OpsHome::new(&self.home).inspection_revision(session)?;
        if basis.branch != viewer.1 {
            return Err(worth_query_host::Error::snapshot_stale(basis.head).into());
        }
        if self
            .revision
            .as_ref()
            .is_some_and(|old| old.access != basis.access)
        {
            self.clear();
        }
        self.drain()?;
        self.read(session, viewer, &basis)?;
        // A grant can lapse or a different branch can be selected during
        // the journal walk. Never leave the previous model visible on refusal.
        let current = OpsHome::new(&self.home).inspection_revision(session)?;
        if !current.same_authority(&basis)
            || self
                .moves
                .as_ref()
                .map(|moves| moves.changed())
                .transpose()
                .map_err(|_| Error::Poisoned)?
                .unwrap_or(false)
        {
            return Err(worth_query_host::Error::snapshot_stale(basis.head).into());
        }
        self.revision = Some(basis);
        self.model.generation += 1;
        Ok(true)
    }

    fn clear(&mut self) {
        self.rows.clear();
        self.changes.clear();
        self.lagged = 0;
        self.model.view = None;
        self.model.health = None;
        self.revision = None;
    }

    /// Explicit reload on the next refresh.
    pub fn invalidate(&self) {
        self.reload.store(true, Ordering::Release);
    }

    /// Shows `row`, which the app read through the inspected session; a
    /// later change to the row marks it stale, and a new principal or
    /// branch drops it.
    pub fn inspect(&mut self, row: RowView) {
        if self.rows.len() >= self.policy.inspected_rows.get()
            && !self.rows.contains_key(&row.entity())
        {
            self.rows.pop_first();
        }
        self.rows.insert(row.entity(), row);
        if let Some(view) = self.model.view.as_mut() {
            view.rows = self.rows.values().cloned().collect();
        }
    }

    pub fn model(&self) -> &DockModel {
        &self.model
    }

    /// The model as a self-contained HTML panel.
    pub fn render_html(&self) -> String {
        html::render(&self.model)
    }

    /// Releases the change stream (a live holder of the home), so the home
    /// can close; the next refresh subscribes again.
    pub fn detach(&mut self) {
        self.stream = None;
        self.moves = None;
        let _removed = self.tap.watch(None);
    }

    fn follow(&mut self, session: &Session<P>, viewer: (EntityId, BranchId)) -> Result<(), Error> {
        self.detach();
        self.clear();
        let moves = session.branch_moves();
        let input = self.input.clone();
        moves
            .listen(move || input.publish(()).notify())
            .map_err(|_| Error::Poisoned)?;
        let stream = session.changes()?;
        let input = self.input.clone();
        stream.on_dirty(move || input.publish(()).notify())?;
        self.tap.watch(Some(Watcher {
            viewer,
            changes: Arc::downgrade(&self.input),
        }))?;
        self.moves = Some(moves);
        self.stream = Some(stream);
        self.viewer = Some(viewer);
        self.purpose = session.purpose();
        Ok(())
    }

    /// Takes the row changes the stream delivered since the last refresh.
    fn drain(&mut self) -> Result<(), Error> {
        let Some(stream) = self.stream.as_mut() else {
            return Ok(());
        };
        match stream.poll()? {
            Frame::Delta(changes) => changes.into_iter().for_each(|change| self.note(change)),
            Frame::Reset(missed) => {
                self.lagged += missed;
                self.rows.values_mut().for_each(RowView::mark_stale);
            }
            Frame::Pending { .. } | Frame::Quiet => {}
        }
        Ok(())
    }

    fn note(&mut self, change: RowChange) {
        match change.kind {
            ChangeKind::Removed => {
                self.rows.remove(&change.entity);
            }
            ChangeKind::Inserted | ChangeKind::Updated { .. } => {
                if let Some(row) = self.rows.get_mut(&change.entity) {
                    row.mark_stale();
                }
            }
        }
        if self.changes.len() >= self.policy.changes.get() {
            self.changes.pop_front();
        }
        self.changes.push_back(change);
    }

    fn read(
        &mut self,
        session: &Session<P>,
        viewer: (EntityId, BranchId),
        basis: &InspectionRevision,
    ) -> Result<(), Error> {
        let (principal, branch) = viewer;
        let branches = basis
            .catalog
            .iter()
            .map(|(name, id)| BranchView {
                name: name.clone(),
                branch: *id,
                current: *id == branch,
            })
            .collect();
        let lines = (session.history().lines()?.iter())
            .map(|line| LineView {
                name: None,
                line: line.line(),
                parent: line.parent(),
                commit: line.forked_at(),
            })
            .collect();
        let bookmarks = (session.history().bookmarks()?.iter())
            .map(|mark| LineView {
                name: Some(mark.name().to_owned()),
                line: mark.origin(),
                parent: mark.origin(),
                commit: mark.commit(),
            })
            .collect();
        self.model.view = Some(InspectorView {
            principal,
            branch,
            history: walk(session, basis.head, self.policy.history_depth.get())?,
            branches,
            lines,
            bookmarks,
            changes: self.changes.iter().cloned().collect(),
            lagged: self.lagged,
            rows: self.rows.values().cloned().collect(),
            transactions: self.tap.disclosed(session)?,
        });
        let ops = OpsHome::new(&self.home);
        self.model.health = Some(HealthView {
            census: ops.census()?,
            cache: ops.cache_stats(),
            budget: ops.storage_budget(),
            media: ops.media_counters(),
            tap_missed: self.tap.missed()?,
        });
        Ok(())
    }
}

/// The journaled history of the session's branch from `head`, newest
/// first, following first parents until the journal discloses no more.
fn walk<P: worth_query_decl::lowering::ProgramScope>(
    session: &Session<P>,
    head: CommitId,
    depth: usize,
) -> Result<Vec<CommitView>, Error> {
    let mut history = Vec::new();
    let mut next = Some(head);
    while let Some(commit) = next.take()
        && history.len() < depth
    {
        let Some(record) = session.history().commit_info(commit)? else {
            break;
        };
        next = record.parents().first().copied();
        history.push(CommitView {
            commit,
            kind: record.kind(),
            parents: record.parents().to_vec(),
            at: record.timestamp(),
            summary: FieldCell::summary(record.summary()),
            actor: FieldCell::of(Some(record.actor())),
        });
    }
    Ok(history)
}
