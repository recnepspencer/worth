//! Judge a completed draft under the target's ordinary transaction rules.
use worth_merge_algebra::disclosure::{classify_visible, VisibleAnswer};

use super::draft::DraftBasis;
use super::outcome::MergeWork;
use super::settlement::{self, JudgedMerge};
use super::{Decided, Denial, WorthQueryMergePreview};

impl DraftBasis<'_> {
    /// Draft the merge, and judge it where nothing in it conflicts.
    pub(super) fn decide(&self) -> Result<Decided, Denial> {
        let draft = self.draft()?;
        let unchanged = match self.patch {
            Some(_) => draft.touched == 0 && draft.conflicts.is_empty(),
            None => draft.source_unchanged,
        };
        let reported = draft.changes.len() + draft.conflicts.len();
        match classify_visible(self.shown.is_whole(), unchanged, reported) {
            VisibleAnswer::AlreadyCurrent => return Ok(Decided::AlreadyCurrent),
            VisibleAnswer::Decided => {}
        }
        let bases = self.regions.bases();
        let read = self.shown.is_whole().then(|| MergeWork {
            bases: bases.map(|base| *base.identity()).collect(),
            review: self.review,
            records: draft.touched,
            commits: self.regions.walked(),
        });
        let mut preview = WorthQueryMergePreview {
            changes: draft.changes,
            conflicts: draft.conflicts,
            read,
            authorization: None,
        };
        if !self.shown.is_whole() {
            return Ok(Decided::Shown(preview));
        }
        if !preview.conflicts.is_empty() {
            return Ok(Decided::Conflicted(preview));
        }
        let target = self.target.basis().relational_basis();
        let source = match self.patch {
            Some(edge) => edge.after().basis().relational_basis(),
            None => self.source.basis().relational_basis(),
        };
        let batch = draft.intents.into_batch();
        match settlement::judge(
            self.runtime,
            self.execution,
            (target, source),
            batch,
            draft.naming,
        )? {
            JudgedMerge::Admitted(proposal) => Ok(Decided::Clean(preview, proposal)),
            JudgedMerge::Violates(conflict) => {
                preview.conflicts.push(conflict);
                Ok(Decided::Conflicted(preview))
            }
        }
    }
}
