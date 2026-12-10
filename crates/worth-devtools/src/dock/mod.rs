//! The governed DevTools dock: one inspector over one [`Session`], driven
//! purely by the session's change-stream wakes. A refresh with no wake
//! pending reads nothing; a wake arrives only for a commit the session's
//! principal can observe, so a commit touching only hidden rows costs the
//! dock nothing and tells it nothing. Every row, commit, branch and
//! refusal it shows comes through the session's own disclosure (S8).

mod html;
mod model;

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use worth_query_host::{
    BranchId, ChangeDelivery, ChangeKind, ChangeStream, CommitId, EntityId, Home, ReadAccess,
    RowChange, Session,
};

pub use model::{BranchView, CommitView, DockModel, HealthView, InspectorView, LineView};

use crate::error::Error;
use crate::field::{FieldCell, RowView};
use crate::tap::{TransactionTap, TransactionTapConfig, Watcher};

/// How far back the dock walks the branch journal.
const HISTORY_DEPTH: usize = 32;
/// How many row changes and inspected rows the dock keeps.
const KEPT: usize = 256;

/// A docked inspector over one home, following one session at a time.
pub struct DevToolsDock<P> {
    home: Home<P>,
    tap: TransactionTap<P>,
    wake: Arc<dyn Fn() + Send + Sync>,
    dirty: Arc<AtomicBool>,
    stream: Option<ChangeStream>,
    /// The principal and branch the dock's state was disclosed to.
    viewer: Option<(EntityId, BranchId)>,
    changes: VecDeque<RowChange>,
    lagged: u64,
    rows: BTreeMap<EntityId, RowView>,
    model: DockModel,
}

impl<P> DevToolsDock<P> {
    /// Docks on `home`, tapping its transactions under `config`. `wake` is
    /// called whenever the inspected session can observe a new commit, and
    /// when a write its principal routed through the tap on its branch is
    /// refused; it should only schedule a repaint that calls
    /// [`Self::refresh`].
    pub fn attach(
        home: &Home<P>,
        config: TransactionTapConfig,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, Error> {
        Ok(Self {
            home: home.clone(),
            tap: TransactionTap::open(home, config)?,
            wake: Arc::new(wake),
            dirty: Arc::new(AtomicBool::new(true)),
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
        let viewer = (session.principal(), session.branch()?);
        if self.viewer != Some(viewer) || self.stream.is_none() {
            self.follow(session, viewer)?;
        }
        if !self.dirty.swap(false, Ordering::SeqCst) {
            return Ok(false);
        }
        if let Err(error) = self.drain().and_then(|()| self.read(session, viewer)) {
            // Still out of date: the next refresh tries again.
            self.dirty.store(true, Ordering::SeqCst);
            return Err(error);
        }
        Ok(true)
    }

    /// Marks the model out of date, so the next refresh reads the home: a
    /// UI's explicit reload. Ordinary updates arrive by wake alone.
    pub fn invalidate(&self) {
        self.dirty.store(true, Ordering::SeqCst);
    }

    /// Shows `row`, which the app read through the inspected session; a
    /// later change to the row marks it stale, and a new principal or
    /// branch drops it.
    pub fn inspect(&mut self, row: RowView) {
        if self.rows.len() >= KEPT && !self.rows.contains_key(&row.entity()) {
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
    }

    fn follow(&mut self, session: &Session<P>, viewer: (EntityId, BranchId)) -> Result<(), Error> {
        self.stream = None;
        if self.viewer != Some(viewer) {
            self.rows.clear();
            self.changes.clear();
            self.lagged = 0;
            self.model.view = None;
        }
        let stream = session.subscribe_changes()?;
        let (dirty, wake) = (self.dirty.clone(), self.wake.clone());
        stream.on_dirty(move || {
            dirty.store(true, Ordering::SeqCst);
            wake();
        })?;
        self.tap.watch(Some(Watcher {
            viewer,
            dirty: self.dirty.clone(),
            wake: self.wake.clone(),
        }))?;
        self.stream = Some(stream);
        self.viewer = Some(viewer);
        self.dirty.store(true, Ordering::SeqCst);
        Ok(())
    }

    /// Takes the row changes the stream delivered since the last refresh.
    fn drain(&mut self) -> Result<(), Error> {
        let Some(stream) = self.stream.as_mut() else {
            return Ok(());
        };
        match stream.poll()? {
            ChangeDelivery::Changes(changes) => {
                changes.into_iter().for_each(|change| self.note(change))
            }
            ChangeDelivery::Lagged { missed } => {
                self.lagged += missed;
                self.rows.values_mut().for_each(RowView::mark_stale);
            }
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
        if self.changes.len() >= KEPT {
            self.changes.pop_front();
        }
        self.changes.push_back(change);
    }

    fn read(&mut self, session: &Session<P>, viewer: (EntityId, BranchId)) -> Result<(), Error> {
        let (principal, branch) = viewer;
        let head = session.pin()?.commit();
        let branches = (session.branches().list("")?.into_iter())
            .map(|(name, id)| BranchView {
                name,
                branch: id,
                current: id == branch,
            })
            .collect();
        let history = session.history();
        let lines = (history.lines()?.iter())
            .map(|line| LineView {
                name: None,
                line: line.line(),
                parent: line.parent(),
                commit: line.forked_at(),
            })
            .collect();
        let bookmarks = (history.bookmarks()?.iter())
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
            history: walk(session, head)?,
            branches,
            lines,
            bookmarks,
            changes: self.changes.iter().copied().collect(),
            lagged: self.lagged,
            rows: self.rows.values().cloned().collect(),
            transactions: self.tap.disclosed(session)?,
        });
        let storage = self.home.storage();
        self.model.health = Some(HealthView {
            census: self.home.census()?,
            cache: storage.cache_stats(),
            budget: storage.storage_budget(),
            media: self.home.media_counters(),
            tap_missed: self.tap.missed()?,
        });
        self.model.generation += 1;
        Ok(())
    }
}

/// The journaled history of the session's branch from `head`, newest
/// first, following first parents until the journal discloses no more.
fn walk<P>(session: &Session<P>, head: CommitId) -> Result<Vec<CommitView>, Error> {
    let mut history = Vec::new();
    let mut next = Some(head);
    while let Some(commit) = next.take()
        && history.len() < HISTORY_DEPTH
    {
        let Some(record) = session.commit_info(commit)? else {
            break;
        };
        next = record.parents().first().copied();
        history.push(CommitView {
            commit,
            kind: record.kind(),
            parents: record.parents().to_vec(),
            at: record.timestamp(),
            summary: FieldCell::of(Some(record.summary())),
            actor: FieldCell::of(Some(record.actor())),
        });
    }
    Ok(history)
}
