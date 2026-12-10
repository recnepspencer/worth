//! Previewing a merge, entirely in memory over one root: the three-way
//! merge is built as its merge commit's transaction would be but never
//! sealed or published, so a preview writes nothing — no WAL record, no
//! LSN, no branch — and needs no leave to fork the target. Its merged rows
//! are checked against the graph laws and row rules exactly as the merge
//! commit would be, so the preview reports as a conflict each refusal the
//! merge itself would meet, and a clean preview is a merge the laws admit.
//! The rows a clean merge would land are disclosed to one principal as
//! the target would show them once they landed.

use std::collections::BTreeSet;

use worth_authz::Audience;
use worth_id::{BranchId, EntityId};

use super::merging::{merge_inputs, written, MergeInputs, MergePreview};
use super::Home;
use crate::commit::Tx;
use crate::git::{ConflictKind, MergeConflict, Resolutions};
use crate::lifecycle::{admit, PreviewMergeOp};
use crate::rows::{directory_key, RowKey, RowSpace};
use crate::view::{ReadView, RowDiff};
use crate::Error;

/// What merging would do now and, when it would land, the rows it would
/// land as one principal may observe them.
// v2-guard: plain-data
#[derive(Clone, Debug)]
pub struct MergeLanding {
    pub preview: MergePreview,
    /// Every aspect row the merge would change on the target, disclosed
    /// as the target would show it to the principal once landed; `None`
    /// while a conflict blocks the merge. Derived outputs are recomputed
    /// by the merge commit's own seal, so none is listed.
    pub landed: Option<Vec<RowDiff>>,
}

impl Home {
    /// What merging `source` into `target` would do now. A three-way merge
    /// whose rows merge cleanly is checked against the laws its merge
    /// commit would meet, each refusal reported as a law conflict.
    pub fn preview_merge(
        &self,
        target: BranchId,
        source: BranchId,
        resolutions: &Resolutions,
    ) -> Result<MergePreview, Error> {
        Ok(self.previewed(target, source, resolutions, None)?.preview)
    }

    /// [`Home::preview_merge`], with the rows the merge would land as
    /// `principal` would see them on `target` once landed. Like the
    /// preview it writes nothing and reads one root.
    pub fn preview_landing(
        &self,
        target: BranchId,
        source: BranchId,
        resolutions: &Resolutions,
        principal: EntityId,
    ) -> Result<MergeLanding, Error> {
        self.previewed(target, source, resolutions, Some(principal))
    }

    fn previewed(
        &self,
        target: BranchId,
        source: BranchId,
        resolutions: &Resolutions,
        principal: Option<EntityId>,
    ) -> Result<MergeLanding, Error> {
        // One fence per operation: a preview, up to date or fast-forward
        // too, is refused once the home began closing.
        let pass = admit::<PreviewMergeOp>(&self.shared.admission)?;
        let root = self.root()?;
        let (into, from, bases, digest) = self.plan(&root, target, source, resolutions)?;
        let up_to_date = bases.contains(&from);
        let fast_forward = !up_to_date && bases.contains(&into);
        let view = match principal {
            Some(principal) => Some(ReadView::at(
                self.shared.schema.clone(),
                root.clone(),
                Audience::new(principal, target, self.now()?),
                None,
            )?),
            None => None,
        };
        let (conflicts, landed) = if up_to_date {
            (Vec::new(), Some(Vec::new()))
        } else if fast_forward {
            let landed = match view {
                Some(view) => Some(landed(
                    &view,
                    &root.commit(from)?.snapshot.rows,
                    written(&root, from, into)?,
                )?),
                None => None,
            };
            (Vec::new(), landed)
        } else {
            let inputs = merge_inputs(&root, (into, from), &bases)?;
            let tx = self.begin_on(&pass, root.clone(), target, None)?;
            match (self.merged(tx, &inputs, resolutions)?, view) {
                (Ok(tx), Some(view)) => {
                    let rows = tx.candidate(tx.reference.clock + 1)?.rows;
                    let keys = tx.rows.changes()?.iter().map(|change| change.key).collect();
                    (Vec::new(), Some(landed(&view, &rows, keys)?))
                }
                (Ok(_), None) => (Vec::new(), None),
                (Err(conflicts), _) => (conflicts, None),
            }
        };
        Ok(MergeLanding {
            preview: MergePreview {
                digest,
                conflicts,
                fast_forward,
                up_to_date,
            },
            landed,
        })
    }

    /// The transaction holding the three-way merge of `inputs` onto the
    /// begun `tx`, or the conflicts it would meet: its row conflicts, else
    /// the law or row rule its merged rows break — the unique claims the
    /// merge moves included — as one [`ConflictKind::Law`] conflict at the
    /// entity refused.
    fn merged(
        &self,
        tx: Tx,
        inputs: &MergeInputs,
        resolutions: &Resolutions,
    ) -> Result<Result<Tx, Vec<MergeConflict>>, Error> {
        let rows = (&inputs.bases[..], &inputs.source);
        let (mut tx, conflicts) = match self.three_way_on(tx, rows, &inputs.keys, resolutions) {
            Ok(merged) => merged,
            Err(refused) => return law_conflicts(Err(refused)).map(Err),
        };
        if !conflicts.is_empty() {
            return Ok(Err(conflicts));
        }
        let broken = law_conflicts(tx.check())?;
        Ok(match broken.is_empty() {
            true => Ok(tx),
            false => Err(broken),
        })
    }
}

/// The rows of `keys` that `merged` would change on `view`'s head, as its
/// audience would see them there.
fn landed(
    view: &ReadView,
    merged: &RowSpace,
    keys: BTreeSet<RowKey>,
) -> Result<Vec<RowDiff>, Error> {
    let mut diffs = Vec::new();
    view.diff_onto(merged, keys, &mut |diff| {
        diffs.push(diff);
        Ok(())
    })?;
    Ok(diffs)
}

/// A law or row-rule refusal of the merged rows as the one conflict it
/// stands for; any other refusal is the preview's own.
fn law_conflicts(checked: Result<(), Error>) -> Result<Vec<MergeConflict>, Error> {
    let entity = match checked {
        Ok(()) => return Ok(Vec::new()),
        Err(
            Error::Law { entity, .. } | Error::OneOf { entity } | Error::Invariant { entity, .. },
        ) => entity,
        Err(other) => return Err(other),
    };
    Ok(vec![MergeConflict {
        key: directory_key(entity),
        kind: ConflictKind::Law,
    }])
}
