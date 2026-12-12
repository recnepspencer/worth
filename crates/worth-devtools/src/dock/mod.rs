//! The governed DevTools dock: one inspector over one [`Session`], driven
//! by the wakes of what that session may observe. A refresh with no wake
//! pending reads nothing; a wake arrives only for a commit its principal
//! can observe or a move of its own rights, so a commit touching only
//! hidden rows costs the dock nothing and tells it nothing. Everything it
//! shows comes through the session's own disclosure (S8) and is dropped
//! the moment nothing vouches for it any more: on a move of the session's
//! rights, a refusal, another viewer, or a detach.

mod follow;
mod model;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use worth_query_host::{
    BranchId, ChangeKind, CommitId, EntityId, Frame, Home, RowChange, Session, Timestamp,
};

pub use model::{BranchView, CommitView, DockModel, InspectorView, LineView};

use crate::error::Error;
use crate::field::{FieldCell, RowView};
use crate::panel::Panel;
use crate::tap::{TransactionTap, TransactionTapConfig, Watcher};
use crate::viewer::{Bell, Viewer};
use follow::Follow;

/// How far back the dock walks the branch journal.
const HISTORY_DEPTH: usize = 32;
/// How many row changes and inspected rows the dock keeps.
const KEPT: usize = 256;

/// What the dock gathered for its viewer since it last began afresh.
#[derive(Default)]
struct Gathered {
    changes: VecDeque<RowChange>,
    lagged: u64,
    rows: BTreeMap<EntityId, RowView>,
    /// Rows the app handed over past [`KEPT`], not shown.
    dropped: BTreeSet<EntityId>,
}

/// A docked inspector over one home, following one session at a time.
pub struct DevToolsDock<P> {
    home: Home<P>,
    tap: TransactionTap<P>,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// Who the dock's state was disclosed to, and what vouches for it.
    follow: Option<Follow>,
    gathered: Gathered,
    model: DockModel,
}

impl<P> DevToolsDock<P> {
    /// Docks on `home`, tapping its transactions under `config`. `wake` is
    /// called whenever the inspected session can observe a new commit, when
    /// what it may see moves, and when a write its principal routed through
    /// the tap on its branch is refused; it should only schedule a repaint
    /// that calls [`Self::refresh`]. See [`Self::next_posture_boundary`]
    /// for the one change no wake announces.
    pub fn attach(
        home: &Home<P>,
        config: TransactionTapConfig,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, Error> {
        Ok(Self {
            home: home.clone(),
            tap: TransactionTap::open(home, config)?,
            wake: Arc::new(wake),
            follow: None,
            gathered: Gathered::default(),
            model: DockModel::default(),
        })
    }

    /// The dock's tap: clone it into the code that writes, and route each
    /// write through [`TransactionTap::run`] to see its timing and refusal.
    pub fn tap(&self) -> &TransactionTap<P> {
        &self.tap
    }

    /// Brings the model up to date with what `session` may observe, and
    /// says whether it read anything. Without a wake or a lapsed right
    /// since the last refresh it reads nothing. A session with another
    /// principal, purpose or branch drops everything disclosed to the old
    /// one; a move of the session's own rights drops the inspected rows and
    /// the row changes, for the app to read again; a refusal drops it all.
    pub fn refresh(&mut self, session: &Session<P>) -> Result<bool, Error> {
        let read = self.read_if_due(session);
        if read.is_err() {
            self.forget();
            if let Some(follow) = &self.follow {
                // Still out of date: the next refresh tries again.
                follow.bell.mark();
            }
        }
        read
    }

    /// Marks the model out of date, so the next refresh reads the home: a
    /// UI's explicit reload. Ordinary updates arrive by wake alone.
    pub fn invalidate(&self) {
        if let Some(follow) = &self.follow {
            follow.bell.mark();
        }
    }

    /// When the inspected session's rights next move with no commit and no
    /// wake (a grant lapsing, say): schedule a repaint for then, as `wake`
    /// does for every other change.
    pub fn next_posture_boundary(&self) -> Option<Timestamp> {
        self.follow.as_ref().and_then(Follow::until)
    }

    /// Shows `row`, which the app read through the inspected session after
    /// its last refresh, and answers whether there is a view to show it in.
    /// A later change to the row marks it stale and drops its values, which
    /// the session may no longer be allowed. The dock shows 256 rows; past
    /// them it drops the lowest ids and counts them in
    /// [`InspectorView::rows_dropped`].
    pub fn inspect(&mut self, row: RowView) -> bool {
        let Some(view) = self.model.view.as_mut() else {
            return false;
        };
        let Gathered { rows, dropped, .. } = &mut self.gathered;
        dropped.remove(&row.entity());
        rows.insert(row.entity(), row);
        if rows.len() > KEPT {
            dropped.extend(rows.pop_first().map(|(entity, _)| entity));
        }
        view.rows = rows.values().cloned().collect();
        view.rows_dropped = dropped.len();
        true
    }

    pub fn model(&self) -> &DockModel {
        &self.model
    }

    /// The model as a self-contained HTML panel.
    pub fn render_html(&self) -> String {
        Panel::html(&self.model.panels())
    }

    /// Releases the dock's subscriptions (live holders of the home), so the
    /// home can close, and everything they vouched for; the next refresh
    /// subscribes and reads again.
    pub fn detach(&mut self) {
        self.follow = None;
        self.forget();
    }

    /// Drops everything disclosed.
    fn forget(&mut self) {
        self.gathered = Gathered::default();
        if self.model.view.take().is_some() {
            self.model.generation += 1;
        }
    }

    fn read_if_due(&mut self, session: &Session<P>) -> Result<bool, Error> {
        let viewer = Viewer::of(session)?;
        if (self.follow.as_ref()).is_none_or(|follow| follow.viewer != viewer) {
            self.detach();
            let bell = Arc::new(Bell::rung(self.wake.clone()));
            self.tap.watch(Watcher {
                viewer,
                bell: Arc::downgrade(&bell),
            })?;
            self.follow = Some(Follow::start(session, viewer, bell)?);
        }
        let Some(follow) = self.follow.as_mut() else {
            return Ok(false);
        };
        let lapsed = match follow.until() {
            Some(until) => self.home.clock()? >= until,
            None => false,
        };
        if !follow.bell.answer() && !lapsed {
            return Ok(false);
        }
        let view = loop {
            self.gathered.take(follow.poll()?);
            let (view, named) = self.gathered.read(session, viewer, &self.tap)?;
            if follow.vouches(session, named)? {
                break view;
            }
        };
        self.model.view = Some(view);
        self.model.generation += 1;
        Ok(true)
    }
}

impl Gathered {
    /// Takes what the stream delivered since the last refresh. A reset
    /// cannot say whether the viewer's rights moved or commits were missed,
    /// so nothing gathered before it stands.
    fn take(&mut self, frame: Frame<u64, Vec<RowChange>>) {
        match frame {
            Frame::Delta(changes) => changes.into_iter().for_each(|change| self.note(change)),
            Frame::Reset(missed) => {
                *self = Self {
                    lagged: self.lagged + missed,
                    ..Self::default()
                };
            }
            Frame::Pending { .. } | Frame::Quiet => {}
        }
    }

    fn note(&mut self, change: RowChange) {
        match change.kind {
            ChangeKind::Removed => {
                self.rows.remove(&change.entity);
                self.dropped.remove(&change.entity);
            }
            ChangeKind::Inserted | ChangeKind::Updated { .. } => {
                if let Some(row) = self.rows.get_mut(&change.entity) {
                    row.expire();
                }
            }
        }
        if self.changes.len() >= KEPT {
            self.changes.pop_front();
        }
        self.changes.push_back(change);
    }

    /// The view as `session` observes it now, and every branch it names.
    fn read<P>(
        &self,
        session: &Session<P>,
        viewer: Viewer,
        tap: &TransactionTap<P>,
    ) -> Result<(InspectorView, BTreeSet<BranchId>), Error> {
        let head = session.pin_branch(viewer.branch)?.commit();
        let branches: Vec<_> = (session.branches().list("")?.into_iter())
            .map(|(name, id)| BranchView {
                name,
                branch: id,
                current: id == viewer.branch,
            })
            .collect();
        let history = session.history();
        let (lines, bookmarks) = (history.lines()?, history.bookmarks()?);
        let named = (branches.iter().map(|branch| branch.branch))
            .chain(lines.iter().map(|line| line.line()))
            .chain(bookmarks.iter().map(|mark| mark.pin()))
            .collect();
        let lines = (lines.iter())
            .map(|line| LineView {
                name: None,
                line: line.line(),
                parent: line.parent(),
                commit: line.forked_at(),
            })
            .collect();
        let bookmarks = (bookmarks.iter())
            .map(|mark| LineView {
                name: Some(mark.name().to_owned()),
                line: mark.origin(),
                parent: mark.origin(),
                commit: mark.commit(),
            })
            .collect();
        let view = InspectorView {
            principal: viewer.principal,
            purpose: viewer.purpose,
            branch: viewer.branch,
            history: walk(session, head)?,
            branches,
            lines,
            bookmarks,
            changes: self.changes.iter().cloned().collect(),
            lagged: self.lagged,
            rows: self.rows.values().cloned().collect(),
            rows_dropped: self.dropped.len(),
            transactions: tap.disclosed(session)?,
        };
        Ok((view, named))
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
            summary: FieldCell::summary(record.summary()),
            actor: FieldCell::of(Some(record.actor())),
        });
    }
    Ok(history)
}
