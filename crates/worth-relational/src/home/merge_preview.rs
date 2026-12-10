//! Previewing a merge, entirely in memory over one root: the three-way
//! merge is built as its merge commit's transaction would be but never
//! sealed or published, so a preview writes nothing — no WAL record, no
//! LSN, no branch — and needs no leave to fork the target. Its merged rows
//! are checked against the graph laws and row rules exactly as the merge
//! commit would be, so the preview reports as a conflict each refusal the
//! merge itself would meet, and a clean preview is a merge the laws admit.
//! The rows a clean merge would land are disclosed to one principal as
//! the target would show them once they landed.
//!
//! A landing for one principal is a function of what it may see alone
//! (S8): it lists only the conflicts on entities it may read on either
//! side, takes every other conflict as kept on the target for its answer
//! only, and works all of it out on the one root it began on.

use worth_id::BranchId;

use super::merging::{merge_inputs, written, MergeInputs, MergePreview};
use super::Home;
use crate::commit::{DbRoot, Tx};
use crate::git::{ConflictKind, MergeConflict, Resolutions, Side};
use crate::lifecycle::{admit, GatePass, PreviewMergeOp};
use crate::rows::{directory_key, RowSpace};
use crate::view::{Landing, ReadView, Reader};
use crate::Error;

/// What merging would do now and, when it would land, what it would land
/// as one principal may observe it.
// v2-guard: plain-data
#[derive(Clone, Debug)]
pub struct MergeLanding {
    /// The plan as asked: its digest seals the resolutions given. Its
    /// conflicts are only those on entities the principal may read on the
    /// target or the source.
    pub preview: MergePreview,
    /// Every aspect row and relation edge the merge would change on the
    /// target, disclosed as the target would show them to the principal
    /// once landed, with every conflict it may not see kept on the target;
    /// `None` while a conflict it may see (or the laws) blocks the merge.
    /// Derived outputs are recomputed by the merge commit's own seal, so
    /// none is listed.
    pub landed: Option<Landing>,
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
    /// `reader` would see them on `target` once landed. Like the preview it
    /// writes nothing and reads one root.
    pub fn preview_landing(
        &self,
        target: BranchId,
        source: BranchId,
        resolutions: &Resolutions,
        reader: impl Into<Reader>,
    ) -> Result<MergeLanding, Error> {
        self.previewed(target, source, resolutions, Some(reader.into()))
    }

    fn previewed(
        &self,
        target: BranchId,
        source: BranchId,
        resolutions: &Resolutions,
        reader: Option<Reader>,
    ) -> Result<MergeLanding, Error> {
        // One fence per operation: a preview, up to date or fast-forward
        // too, is refused once the home began closing.
        let pass = admit::<PreviewMergeOp>(&self.shared.admission)?;
        let root = self.root()?;
        let (into, from, bases, digest) = self.plan(&root, target, source, resolutions)?;
        let up_to_date = bases.contains(&from);
        let inputs = merge_inputs(&root, (into, from), &bases)?;
        // A history that fast-forwards still lands a merge commit when the
        // target's policy needs one to record the merge's approvals on.
        let fast_forward = !up_to_date
            && bases.contains(&into)
            && !self.lands_by_commit(&root, target, &inputs)?;
        let views = match reader {
            Some(reader) => {
                let now = self.now()?;
                let view = |branch| {
                    let audience = reader.on(branch, now);
                    ReadView::at(self.shared.schema.clone(), root.clone(), audience, None)
                };
                Some((view(target)?, view(source)?))
            }
            None => None,
        };
        let source_rows = &root.commit(from)?.snapshot.rows;
        let (conflicts, landed) = match (up_to_date, fast_forward, &views) {
            (true, _, _) => (Vec::new(), views.as_ref().map(|_| Landing::default())),
            (false, true, None) => (Vec::new(), None),
            (false, true, Some((view, _))) => {
                let keys = written(&root, from, into)?;
                let landing = view.landing_onto(source_rows, source_rows, keys)?;
                (Vec::new(), Some(landing))
            }
            (false, false, _) => {
                let merge = Merge {
                    pass: &pass,
                    root: &root,
                    target,
                    inputs: &inputs,
                    source: source_rows,
                };
                match (self.merged_on(&merge, resolutions)?, &views) {
                    (Ok(tx), Some((view, _))) => (Vec::new(), Some(landing(view, &tx, &merge)?)),
                    (Ok(_), None) => (Vec::new(), None),
                    (Err(conflicts), None) => (conflicts, None),
                    (Err(conflicts), Some(views)) => {
                        self.unseen_kept(&merge, resolutions, conflicts, views)?
                    }
                }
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

    /// The conflicts of `conflicts` the principal may see (on an entity it
    /// may read on the target or the source), and what the merge would land
    /// when every other one is kept on the target and none it sees is left.
    fn unseen_kept(
        &self,
        merge: &Merge<'_>,
        resolutions: &Resolutions,
        conflicts: Vec<MergeConflict>,
        (into, from): &(ReadView, ReadView),
    ) -> Result<(Vec<MergeConflict>, Option<Landing>), Error> {
        let (mut seen, mut unseen) = (Vec::new(), Resolutions::new());
        for conflict in conflicts {
            let entity = conflict.entity();
            match into.exists(entity)? || from.exists(entity)? {
                true => seen.push(conflict),
                false => {
                    unseen.choose(&conflict, Side::Target);
                }
            }
        }
        if !seen.is_empty() || unseen == Resolutions::new() {
            return Ok((seen, None));
        }
        let assumed = resolutions.clone().merged_with(&unseen);
        let landed = match self.merged_on(merge, &assumed)? {
            Ok(tx) => Some(landing(into, &tx, merge)?),
            Err(_) => None,
        };
        Ok((seen, landed))
    }

    /// [`Home::merged`] on a transaction begun on `merge`'s root.
    pub(super) fn merged_on(
        &self,
        merge: &Merge<'_>,
        resolutions: &Resolutions,
    ) -> Result<Result<Tx, Vec<MergeConflict>>, Error> {
        let tx = self.begin_on(merge.pass, merge.root.clone(), merge.target, None)?;
        self.merged(tx, merge.inputs, resolutions)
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

/// One three-way merge to work out on one root.
pub(super) struct Merge<'m> {
    pub(super) pass: &'m GatePass<PreviewMergeOp>,
    pub(super) root: &'m std::sync::Arc<DbRoot>,
    pub(super) target: BranchId,
    pub(super) inputs: &'m MergeInputs,
    /// The source head's rows.
    pub(super) source: &'m RowSpace,
}

/// What the merge `tx` holds would land on `view`'s head, as its audience
/// would see it there.
fn landing(view: &ReadView, tx: &Tx, merge: &Merge<'_>) -> Result<Landing, Error> {
    let rows = tx.candidate(tx.reference.clock + 1)?.rows;
    let keys = tx.rows.changes()?.iter().map(|change| change.key).collect();
    view.landing_onto(&rows, merge.source, keys)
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
