//! Previewing a merge, entirely in memory over one root: the three-way
//! merge is built as its merge commit's transaction would be but never
//! sealed or published, so a preview writes nothing — no WAL record, no
//! LSN, no branch — and needs no leave to fork the target. Its merged rows
//! are checked against the graph laws and row rules exactly as the merge
//! commit would be. A disclosed review cannot promise publication:
//! hidden changes are judged only by the trusted preview and the writer.
//! The target, source and proposed target disclose their own values
//! to the reviewing principal.
//!
//! A landing for one principal is a function of what it may see alone
//! (S8): it lists only the conflicts on entities it may read on either
//! side, takes every other conflict as kept on the target for its answer
//! only, and works all of it out on the one root it began on.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_id::{BranchId, CommitId};
use worth_merge::{MergeAdvance, MergePlanDigest};

use super::blind::observing;
use super::merge_inputs::{merge_inputs, written, MergeInputs, Planning};
use super::merging::{merge_advancing, MergePreview};
use super::Home;
use crate::commit::{follow_identified_edges, settle_unsealed, DbRoot, Tx};
use crate::constraints::{FloorCheck, Observes};
use crate::git::{ConflictKind, MergeConflict, Resolutions, Side};
use crate::lifecycle::Transition;
use crate::lifecycle::{admit, GatePass, PreviewMergeOp};
use crate::rows::{directory_key, Draft, RowKey, OUTPUTS};
use crate::schema::RefMove;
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
    /// target, disclosed at each respective placement, with every
    /// conflict the principal may not see kept on the target;
    /// `None` while a conflict it may see (or the laws) blocks the merge.
    /// Derived outputs are settled as the merge commit's own seal settles
    /// them, to judge the laws, but none is listed.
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
        // One fence per operation: a preview, up to date or fast-forward
        // too, is refused once the home began closing.
        let pass = admit::<PreviewMergeOp>(&self.shared.admission)?;
        let root = self.root()?;
        let reviewed = self.reviewed(&pass, &root, (target, source), resolutions, None)?;
        Ok(reviewed.landing.preview)
    }

    /// The preview of merging `source` into `target` on `root`, worked out
    /// for `reader` when one is given: only what it may read decides the
    /// conflicts it is told of, whether the merge fast-forwards, and what
    /// it would land — every manual condition on a row it may not read
    /// escalates unjudged, and every conflict it may not see is kept on the
    /// target — so its answer is a function of what it may see alone.
    pub(super) fn reviewed(
        &self,
        pass: &GatePass<PreviewMergeOp>,
        root: &Arc<DbRoot>,
        (target, source): (BranchId, BranchId),
        resolutions: &Resolutions,
        reader: Option<Reader>,
    ) -> Result<Reviewed, Error> {
        let (into, from, (advance, bases), digest) =
            self.plan(root, target, source, resolutions)?;
        let up_to_date = advance == MergeAdvance::UpToDate;
        let inputs = merge_inputs(root, (into, from), &bases)?;
        let head = &root.head(target)?.snapshot.rows;
        let source_rows = &root.commit(from)?.snapshot.rows;
        let views = match reader {
            Some(reader) => Some(self.views_of(root, (target, source), reader)?),
            None => None,
        };
        let (visible, blind) = match &views {
            Some(views) => (
                self.visible_keys(views, (head, source_rows), &inputs.source_keys)?,
                self.blind_keys(views, (head, source_rows), &inputs.keys)?,
            ),
            None => (inputs.source_keys.clone(), BTreeSet::new()),
        };
        // A history that fast-forwards still lands a merge commit when the
        // target's policy needs one to record the merge's approvals on, or
        // a manual field needs one to decide it — as far as the reader sees.
        let fast_forward = advance == MergeAdvance::FastForward
            && !self.lands_by_commit(root, target, &inputs, &visible)?;
        let schema = &self.shared.schema;
        let covered = root
            .reference(source)?
            .reconciled
            .covers(schema.invariant_digest());
        let observer = views
            .as_ref()
            .map(|views| observing(views, (head, source_rows)));
        let mut captured = None;
        let (mut conflicts, landed, draft) = match (up_to_date, fast_forward) {
            (true, _) => {
                let shown = views.as_ref().map(|_| Landing::default());
                (
                    Vec::new(),
                    shown,
                    Some((RefMove::Merge, Draft::new(head.clone()))),
                )
            }
            (false, true) => {
                if schema.has_floors() && Transition::FastForward.laws().reconcile.required(covered)
                {
                    FloorCheck::review(
                        schema,
                        &root.commit(from)?.snapshot.indexes,
                        source_rows,
                        observer.as_ref(),
                    )?;
                }
                let shown = match &views {
                    Some((view, source_view)) => {
                        let keys = written(root, from, into)?;
                        Some(view.landing_onto(source_rows, source_view, keys)?)
                    }
                    None => None,
                };
                let moved = Draft::new(source_rows.clone());
                (Vec::new(), shown, Some((RefMove::FastForward, moved)))
            }
            (false, false) => {
                let merge = Merge {
                    pass,
                    root,
                    target: (target, from),
                    inputs: &inputs,
                    blind: &blind,
                    observes: observer,
                };
                let (conflicts, merged) = match (
                    self.merged_on(&merge, resolutions, Planning::Capture(&mut captured))?,
                    &views,
                ) {
                    (Ok(tx), _) => (Vec::new(), Some(tx)),
                    (Err(conflicts), None) => (conflicts, None),
                    (Err(conflicts), Some(views)) => {
                        captured = None;
                        self.unseen_kept(&merge, resolutions, conflicts, views)?
                    }
                };
                if let Some(tx) = &merged
                    && schema.has_floors()
                    && tx.transition().laws().reconcile.required(covered)
                {
                    let snapshot = tx.candidate(None)?;
                    FloorCheck::review(
                        schema,
                        &snapshot.indexes,
                        &snapshot.rows,
                        merge.observes.as_ref(),
                    )?;
                }
                let shown = match (&merged, &views) {
                    (Some(tx), Some((view, source))) => Some(landing(view, tx, source)?),
                    _ => None,
                };
                (conflicts, shown, merged.map(|tx| (RefMove::Merge, tx.rows)))
            }
        };
        if conflicts.is_empty()
            && !up_to_date
            && let Some((_, candidate)) = &draft
        {
            let production = root.reference(source)?.is_live().then_some(source_rows);
            if reader.is_some() {
                // S8: never turn an undisclosed change into a posture error.
                // The landing contains no schedules and projects each field
                // independently at the target, source and proposed placement.
                if landed
                    .as_ref()
                    .is_some_and(|shown| shown.changes_secrets(production.is_some()))
                {
                    return Err(Error::EffectPosture { branch: target });
                }
            } else if fast_forward {
                if production.is_none() {
                    crate::commit::check_preview_changes(
                        target,
                        &crate::commit::diff_rows(head, source_rows)?,
                        None,
                    )?;
                }
            } else {
                crate::commit::check_preview_changes(target, &candidate.changes()?, production)?;
            }
        }
        for conflict in &mut conflicts {
            conflict.identify([head, source_rows])?;
        }
        if conflicts.is_empty()
            && let Some(decisions) = captured
        {
            self.shared.lanes.preview.remember(
                root,
                (target, source),
                reader,
                (digest, resolutions),
                &inputs,
                blind,
                decisions,
            );
        }
        Ok(Reviewed {
            landing: MergeLanding {
                preview: MergePreview {
                    digest,
                    conflicts,
                    fast_forward,
                    up_to_date,
                },
                landed,
            },
            plan: (from, bases, digest),
            inputs,
            draft,
            views,
            visible,
        })
    }

    /// The heads of `target` and `source` on `root`, how merging moves the
    /// target with their merge bases, and the digest of the plan
    /// `resolutions` make.
    pub(super) fn plan(
        &self,
        root: &DbRoot,
        target: BranchId,
        source: BranchId,
        resolutions: &Resolutions,
    ) -> Result<Planned, Error> {
        let (into, from) = (root.reference(target)?.head, root.reference(source)?.head);
        let (advance, bases) = root.graph.advance(into, from)?;
        let digest = resolutions.plan(root.home, into, from, &bases)?.digest();
        Ok((into, from, (advance, bases), digest))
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
    ) -> Result<(Vec<MergeConflict>, Option<Tx>), Error> {
        let (mut seen, mut unseen) = (Vec::new(), Resolutions::new());
        for conflict in conflicts {
            let visible = if crate::naming::is_lineage_row(&conflict.key) {
                super::blind::lineage_visible(&conflict.key, [into, from], true)?
            } else {
                into.exists(conflict.entity())? || from.exists(conflict.entity())?
            };
            match visible {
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
        Ok((
            seen,
            self.merged_on(merge, &assumed, Planning::Compute)?.ok(),
        ))
    }

    /// [`Home::merged`] on a transaction begun on `merge`'s root.
    pub(super) fn merged_on(
        &self,
        merge: &Merge<'_>,
        resolutions: &Resolutions,
        planning: Planning<'_>,
    ) -> Result<Result<Tx, Vec<MergeConflict>>, Error> {
        let (target, from) = merge.target;
        let mut tx = self.begin_on(merge.pass, merge.root.clone(), target, None)?;
        tx.advancing = merge_advancing(from);
        tx.previewer = merge.observes.clone();
        self.merged(tx, merge.inputs, (resolutions, merge.blind), planning)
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
        decided: (&Resolutions, &BTreeSet<RowKey>),
        planning: Planning<'_>,
    ) -> Result<Result<Tx, Vec<MergeConflict>>, Error> {
        let (mut tx, conflicts) = match self.merge_on(tx, inputs, decided, planning) {
            Ok(merged) => merged,
            Err(refused) => return law_conflicts(Err(refused)).map(Err),
        };
        if !conflicts.is_empty() {
            return Ok(Err(conflicts));
        }
        // The identified edges follow the merged rows, and the derived
        // outputs (unique keys and index projections among them) settle
        // from them with the claims they move, before the laws judge them,
        // exactly as sealing the merge commit will.
        let workers = self.shared.config.workers;
        let checked = follow_identified_edges(&mut tx)
            .and_then(|()| settle_unsealed(&mut tx, workers))
            .and_then(|()| tx.check());
        let broken = law_conflicts(checked)?;
        Ok(match broken.is_empty() {
            true => Ok(tx),
            false => Err(broken),
        })
    }
}

/// A planned merge: the target and source heads, how the target moves
/// with the merge bases, and the plan's digest.
pub(super) type Planned = (
    CommitId,
    CommitId,
    (MergeAdvance, Vec<CommitId>),
    MergePlanDigest,
);

/// One three-way merge to work out on one root.
pub(super) struct Merge<'m> {
    pub(super) pass: &'m GatePass<PreviewMergeOp>,
    pub(super) root: &'m Arc<DbRoot>,
    /// The target branch and the source head merged into it.
    pub(super) target: (BranchId, CommitId),
    pub(super) inputs: &'m MergeInputs,
    /// The keys whose manual conditions the merge may not judge: rows its
    /// reader may not read.
    pub(super) blind: &'m BTreeSet<RowKey>,
    /// What its reader observes, when it has one: only those claim
    /// collisions and producer refusals decide its answer.
    pub(super) observes: Option<Observes>,
}

/// A preview worked out on one root, with what readiness reads of it.
pub(super) struct Reviewed {
    pub(super) landing: MergeLanding,
    /// The source head, the merge bases and the plan's digest.
    pub(super) plan: (CommitId, Vec<CommitId>, MergePlanDigest),
    pub(super) inputs: MergeInputs,
    /// How the merge would move the target and the rows it would leave
    /// there, every conflict the reader may not see kept on the target;
    /// `None` while a conflict it sees (or a law) blocks the merge.
    pub(super) draft: Option<(RefMove, Draft)>,
    /// The reader's views of the target and the source.
    pub(super) views: Option<(ReadView, ReadView)>,
    /// The source's changed keys the reader reads (all, with no reader).
    pub(super) visible: BTreeSet<RowKey>,
}

/// What the merge `tx` holds would land on `view`'s head, as its audience
/// would see it there.
fn landing(view: &ReadView, tx: &Tx, source: &ReadView) -> Result<Landing, Error> {
    let rows = tx.candidate(None)?.rows;
    let changes = tx.rows.changes()?;
    let authored = changes.iter().filter(|change| change.phase != OUTPUTS);
    let keys = authored.map(|change| change.key).collect();
    view.landing_onto(&rows, source, keys)
}

/// A law or row-rule refusal of the merged rows as the one conflict it
/// stands for; any other refusal is the preview's own.
fn law_conflicts(checked: Result<(), Error>) -> Result<Vec<MergeConflict>, Error> {
    let entity = match checked {
        Ok(()) => return Ok(Vec::new()),
        Err(
            Error::Law { entity, .. }
            | Error::OneOf { entity }
            | Error::Invariant { entity, .. }
            | Error::IdentifiedEdge { entity, .. },
        ) => entity,
        Err(other) => return Err(other),
    };
    Ok(vec![MergeConflict::new(
        directory_key(entity),
        ConflictKind::Law,
    )])
}
