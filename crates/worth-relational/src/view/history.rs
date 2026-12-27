//! History through a view: which commits changed a row, only as far as the
//! audience may see.

use worth_authz::{Disclosure, FieldAccess, RowRef};
use worth_id::{CommitId, EntityId, SchemaAspectId};
use worth_merge::MergeAdvance;

use super::diff::observed_change;
use super::lookup::DisclosedLookup;
use super::selected::Selected;
use super::ReadView;
use crate::git::CommitNode;
use crate::rows::{aspect_key, directory_key, RowSpace};
use crate::Error;

impl ReadView {
    /// Whether what was computed at `standing` outranks what was computed at
    /// `writer`: `standing` is in this view's history, and `writer` is behind
    /// it there or in no part of that history. A commit is in its own
    /// history; one the home does not retain is in none.
    pub fn outranks(&self, standing: CommitId, writer: CommitId) -> Result<bool, Error> {
        let holds = |head, commit| match self.root.graph.advance(head, commit) {
            Ok((advance, _)) => Ok(advance == MergeAdvance::UpToDate),
            Err(Error::UnknownCommit(_)) => Ok(false),
            Err(error) => Err(error),
        };
        let head = self.commit();
        Ok(standing != writer
            && holds(head, standing)?
            && (holds(standing, writer)? || !holds(head, writer)?))
    }

    /// Select this commit or an ancestor, sharing the answer's head fence
    /// and disclosure evidence. On a merge candidate the target commit
    /// selects its published rows, still fenced by the candidate.
    /// The snapshot pin retains blobs only along
    /// this history, even if the branch later disappears.
    pub fn revision(&self, commit: CommitId) -> Result<Self, Error> {
        if commit == self.commit() {
            let mut revision = self.share();
            if self.merged {
                revision.selected = Selected::new(self.root.commit(commit)?);
            }
            return Ok(revision);
        }
        if self.root.graph.advance(self.commit(), commit)?.0 != MergeAdvance::UpToDate {
            return Err(Error::UnknownCommit(commit));
        }
        Ok(Self {
            selected: Selected::new(self.root.commit(commit)?),
            ..self.share()
        })
    }

    /// The commits on this view's first-parent history whose write changed
    /// `aspect` of `entity` as the audience sees it, newest first, at most
    /// `limit`. A write that changes only withheld fields is not listed,
    /// nor one that only sets or clears them.
    pub fn why_changed(
        &self,
        entity: EntityId,
        aspect: SchemaAspectId,
        limit: usize,
    ) -> Result<Vec<CommitId>, Error> {
        let DisclosedLookup::Visible(at) = self.locate(entity)? else {
            return Ok(Vec::new());
        };
        let directory = directory_key(entity);
        let mut key = Some(at.key(aspect));
        let project = |commit: &CommitNode| {
            self.disclose_commit(commit, |disclosure| {
                self.observed_aspect(&commit.snapshot.rows, disclosure, entity, aspect)
            })
        };
        let mut found = Vec::new();
        let mut node = Some(self.selected.commit().clone());
        while let Some(commit) = node.filter(|_| found.len() < limit) {
            let parent = self.first_parent(&commit)?;
            let writes = commit.writes.load()?;
            let wrote = |key| writes.binary_search_by_key(&key, |write| write.key).is_ok();
            let placed = wrote(directory);
            if placed || key.is_some_and(wrote) {
                let before = parent.as_deref().map(project).transpose()?.flatten();
                let after = project(&commit)?;
                if observed_change(before.as_ref(), after.as_ref())
                    && (after.is_some() || self.visible_clear(&commit, entity, aspect)?)
                {
                    found.push(commit.id);
                }
            }
            if placed && let Some(parent) = &parent {
                key = parent
                    .snapshot
                    .rows
                    .placement(entity)?
                    .map(|at| aspect_key(at, entity, aspect));
            }
            node = parent;
        }
        Ok(found)
    }

    /// A visible clear consumes a history slot. A loss of access does not.
    fn visible_clear(
        &self,
        commit: &CommitNode,
        entity: EntityId,
        aspect: SchemaAspectId,
    ) -> Result<bool, Error> {
        self.disclose_commit(commit, |d| {
            self.observes_aspect((&commit.snapshot.rows, d), entity, aspect, false)
        })
    }

    /// Could this audience observe the aspect at this snapshot's placement?
    /// An absent or hidden entity provides no evidence of a visible clear.
    /// Never infer a placement from a row disclosed on another side.
    pub(super) fn observes_aspect(
        &self,
        (rows, disclosure): (&RowSpace, &Disclosure<'_>),
        entity: EntityId,
        aspect: SchemaAspectId,
        secrets_only: bool,
    ) -> Result<bool, Error> {
        let Some(at) = rows.placement(entity)? else {
            return Ok(false);
        };
        let shape = self.shape(aspect)?;
        let row = disclosure.row(RowRef::new(entity, at.scope), &shape)?;
        Ok(row.is_visible()
            && ((!secrets_only && shape.is_empty())
                || (0..shape.len()).any(|i| match row.field_access(i) {
                    FieldAccess::Revealable => true,
                    FieldAccess::Observed => !secrets_only,
                    FieldAccess::Withheld | FieldAccess::Sealed => false,
                })))
    }
}
