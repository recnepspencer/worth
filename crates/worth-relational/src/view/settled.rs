//! The head a sealed commit would publish, read before (and instead of)
//! publishing it: its delta applied in memory to the root it began on.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, RwLock};

pub(crate) type PreviewDiffs = RwLock<BTreeMap<CommitId, Arc<BTreeSet<crate::RowKey>>>>;

use worth_authz::Audience;

use worth_id::CommitId;

use super::selected::Selected;
use super::ReadView;
use crate::commit::{diff_rows, keeps_epoch, DbRoot, Prepared};
use crate::schema::Schema;
use crate::Error;

impl Prepared {
    /// `audience`'s view of `root`, the root this sealed commit began on
    /// with its delta applied and never published. The view is held by
    /// this commit's own session and snapshot pin: they retain the head
    /// the commit began on, never a commit no root of the home names.
    pub fn settled_view(
        &self,
        schema: Schema,
        root: Arc<DbRoot>,
        audience: Audience,
    ) -> Result<ReadView, Error> {
        let (session, pin) = &self.held;
        let mut view = ReadView::at(schema, root, audience, None)?;
        view.held = Some((session.snapshot(), pin.clone()));
        Ok(view)
    }
}

impl ReadView {
    /// Read a settled merge as the target head. Both relation-based disclosure
    /// and ordinary reads must use the same candidate. Never seed AccessCache
    /// with facts about an unpublished head.
    pub fn merged_view(mut self, snapshot: crate::Snapshot) -> Result<Self, Error> {
        let changes = diff_rows(&self.head.snapshot.rows, &snapshot.rows)?;
        self.certified = keeps_epoch(&self.schema, &changes);
        self.access = None;
        self.merged = true;
        self.preview_diffs = Default::default();
        Arc::make_mut(&mut self.head).snapshot = snapshot;
        self.selected = Selected::new(self.head.clone());
        Ok(self)
    }

    /// Whether this view shows a merge candidate, which carries the commit
    /// id of the target it would land on without being that commit.
    pub fn is_candidate(&self) -> bool {
        self.merged
    }

    /// Whether the relation epoch decides these rows. False only on a merge
    /// candidate that moves a row authorization reads: landing it would
    /// start an epoch nothing was computed at.
    pub fn epoch_certified(&self) -> bool {
        self.certified
    }

    /// These rows under this disclosure, for later reads to be compared
    /// with. It holds neither the home open nor its blobs in place, and it
    /// keeps no evidence and no derived graph: nothing is answered through it.
    pub fn basis(&self) -> Self {
        Self {
            selected: Selected::new(self.selected.commit().clone()),
            access: None,
            observed: None,
            held: None,
            ..self.share()
        }
    }

    /// `commit` of the published history this unpublished head settles
    /// over, on the root it was settled on. The candidate never fences it:
    /// what the candidate would hide was disclosed before it.
    pub fn settled_over(&self, commit: CommitId) -> Result<Self, Error> {
        Self::at(
            self.schema.clone(),
            self.root.clone(),
            self.audience,
            Some(commit),
        )
    }
}

impl crate::Tx {
    /// Prepend the unpublished edge to the history cursor. Unlike a merge
    /// projection, it has its own identity, both parents and effective
    /// writes, so the ordinary walk compares the destination and its inputs.
    pub(crate) fn family_view(
        &self,
        snapshot: &crate::Snapshot,
        actor: Audience,
    ) -> Result<ReadView, Error> {
        let mut view = ReadView::at(self.schema.clone(), self.base.clone(), actor, None)?;
        let changes = self.rows.changes()?;
        let mut head = (*view.head).clone();
        head.parents = std::iter::once(head.id)
            .chain(self.advancing.merge_source)
            .collect();
        head.clock = self.commit_clock()?;
        head.branch = self.branch;
        head.kind = self.kind;
        head.id = crate::commit_id(&head.parents, head.clock, b"unpublished-family-check");
        if !keeps_epoch(&self.schema, &changes) {
            head.relation_epoch = head.id;
        }
        head.snapshot = snapshot.clone();
        head.writes = crate::pages::Spilled::new(
            changes
                .iter()
                .map(|change| crate::CommitWrite {
                    key: change.key,
                    phase: change.phase,
                    restamped: change.before.as_ref().map(|atom| atom.cell())
                        == change.after.as_ref(),
                    present: change.after.is_some(),
                    blobs: Vec::new(),
                })
                .collect(),
        );
        view.head = Arc::new(head);
        view.selected = Selected::new(view.head.clone());
        // No evidence keyed by this private edge may leave the attempt.
        view.certified = false;
        Ok(view)
    }
}
