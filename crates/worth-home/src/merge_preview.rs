//! Preview one in-memory merge on one root without sealing or logging. Only disclosed
//! conflicts affect the answer. Hidden disputes keep the target for preview alone.
//! The trusted writer checks the whole candidate before publication.

use super::{
    blind::{observing, Merge, MergePreviewOutcome},
    merge_inputs::{merge_inputs, written, MergeInputs, Planning},
    merging::{merge_advancing, MergePreview},
    proposal::Publication,
    reconcile::fast_forward_reviewed,
    Home,
};
use crate::Error;
use std::{collections::BTreeSet, sync::Arc};
use worth_exec::Work;
use worth_id::{BranchId, BranchMergePair, CommitId};
use worth_merge::MergeAdvance;
use worth_relational::{
    admit, directory_key, settle_unsealed, ConflictKind, DbRoot, Draft, FloorCheck, GatePass,
    InvariantSetDigest, Landing, MergeConflict, Observation, PreviewMergeOp, ReadView, Reader,
    RefMove, Resolutions, RowKey, Transition, Tx, AUTHORED, PRESENCE,
};

/// What merging would do now and, when it would land, what it would land
/// as one principal may observe it.
// v2-guard: plain-data
#[derive(Clone, Debug)]
pub struct MergeLanding {
    /// The plan as asked: its digest seals the resolutions given. Its conflicts are only those
    /// on entities the principal may read on the target or the source.
    pub preview: MergePreview,
    /// Exact even for a source-pinned approval.
    pub target_head: CommitId,
    /// The exact common frontier, even for a source-pinned proposal.
    pub bases: Vec<CommitId>,
    /// Disclosed aspect and edge changes, absent on conflict or law failure.
    /// Derived outputs are settled for checks and excluded from the list.
    pub landed: Option<Landing>,
}
impl Home {
    /// What merging `source` into `target` would do now. A three-way merge
    /// whose rows merge cleanly is checked against the laws its merge
    /// commit would meet, each refusal reported as a law conflict. All of
    /// it spends `work`, and a stop is the answer, never a conflict.
    pub fn preview_merge(
        &self,
        target: BranchId,
        source: BranchId,
        resolutions: &Resolutions,
        work: &Work,
    ) -> Result<MergePreview, Error> {
        // One fence per operation: a preview, up to date or fast-forward
        // too, is refused once the home began closing.
        let pass = admit::<PreviewMergeOp>(&self.shared.admission)?;
        let root = self.root()?;
        let reviewed = self.reviewed(
            (&pass, work),
            &root,
            BranchMergePair { target, source },
            (resolutions, &Publication::default()),
            None,
        )?;
        Ok(reviewed.landing.preview)
    }
    /// Use only visible changes for conflicts, advance and landing. Hidden
    /// manual conditions escalate without evaluating their predicates.
    pub(super) fn reviewed<'v>(
        &self,
        (pass, work): (&GatePass<PreviewMergeOp>, &Work),
        root: &Arc<DbRoot>,
        BranchMergePair { target, source }: BranchMergePair,
        (resolutions, publication): (&Resolutions, &Publication),
        seen: Option<(Reader, &'v (ReadView, ReadView))>,
    ) -> Result<Reviewed<'v>, Error> {
        work.checkpoint()?;
        let (into, from, (advance, bases)) = self.plan(root, target, source)?;
        let up_to_date = advance == MergeAdvance::UpToDate;
        let inputs = merge_inputs(root, (into, from), &bases)?;
        let head = &root.head(target)?.snapshot.rows;
        let source_rows = &root.commit(from)?.snapshot.rows;
        let reader = seen.map(|(reader, _)| reader);
        let views = seen.map(|(_, views)| views);
        let (mut visible, blind) = match &views {
            Some(views) => (
                self.visible_keys(views, (head, source_rows), &inputs.source_keys)?,
                self.blind_keys(views, (head, source_rows), &inputs.keys)?,
            ),
            None => (inputs.source_keys.clone(), BTreeSet::new()),
        };
        let proposal = publication.proposal(
            root.home,
            BranchMergePair { target, source },
            (into, from),
            resolutions,
            Some((&bases, head, &visible)),
        )?;
        let digest = proposal.digest();
        // A history that fast-forwards still lands a merge commit when the
        // target's policy needs one to record the merge's approvals on, or
        // a manual field needs one to decide it — as far as the reader sees.
        let fast_forward = advance == MergeAdvance::FastForward
            && !self.lands_by_commit(
                root,
                BranchMergePair { target, source },
                &inputs,
                &visible,
                publication,
            )?;
        let schema = &self.shared.schema;
        let carried = root.reference(source)?.reconciled;
        let covered = carried.covers(schema.invariant_digest());
        let observer = views
            .as_ref()
            .map(|views| observing(views, (head, source_rows)))
            .transpose()?;
        let (mut derived, mut unassignable) = (Vec::new(), false);
        if let Some(views) = views {
            resolutions.require_disclosed([&views.0, &views.1])?;
        }
        visible.extend(resolutions.derived_writes());
        let mut captured = None;
        let mut snapshot = None;
        let (mut conflicts, landed, draft) = match (up_to_date, fast_forward) {
            (true, _) => {
                snapshot = Some(root.head(target)?.snapshot.clone());
                let shown = views.as_ref().map(|_| Landing::default());
                (
                    Vec::new(),
                    shown,
                    Some((RefMove::Merge, Draft::new(head.clone()))),
                )
            }
            (false, true) => {
                // Trusted, judged as the fast-forward is; a reader is told
                // only of floors over groups it observes.
                match &observer {
                    None => fast_forward_reviewed(schema, root, from, carried, work)?,
                    Some(observes)
                        if schema.has_floors()
                            && Transition::FastForward.laws().reconcile.required(covered) =>
                    {
                        let indexes = &root.commit(from)?.snapshot.indexes;
                        FloorCheck::review(schema, indexes, source_rows, observes)?;
                    }
                    Some(_) => {}
                }
                let shown = match &views {
                    Some((view, source_view)) => {
                        let keys = written(root, from, into)?;
                        Some(view.landing_onto(source_rows, source_view, keys)?)
                    }
                    None => None,
                };
                snapshot = Some(root.commit(from)?.snapshot.clone());
                let moved = Draft::new(source_rows.clone());
                (Vec::new(), shown, Some((RefMove::FastForward, moved)))
            }
            (false, false) => {
                let merge = Merge {
                    pass,
                    work,
                    root,
                    target: (target, from),
                    inputs: &inputs,
                    reader,
                    carried,
                    blind: &blind,
                    observes: observer,
                };
                let (conflicts, merged) = match (
                    self.merged_on(&merge, resolutions, Planning::Capture(&mut captured))?,
                    &views,
                ) {
                    (MergePreviewOutcome::Ready(tx), _) => (Vec::new(), Some(tx)),
                    (MergePreviewOutcome::Blocked { conflicts, .. }, None) => (conflicts, None),
                    (
                        MergePreviewOutcome::Blocked {
                            conflicts,
                            disclosed,
                        },
                        Some(views),
                    ) => {
                        captured = None;
                        self.unseen_kept(&merge, resolutions, conflicts, disclosed, views)?
                    }
                };
                if let Some(tx) = &merged {
                    (derived, unassignable) =
                        tx.preview_disputes(views.map(|(target, source)| [target, source]))?;
                }
                let shown = match (&merged, &views) {
                    (Some(tx), Some((view, source))) => {
                        let settled = tx.candidate(None)?;
                        if let Some(families) = self.shared.families.get() {
                            families.check(tx, &settled, Some(view.audience()), work)?;
                        }
                        if let Some(observes) = merge.observes.as_ref()
                            && schema.has_floors()
                            && tx.transition().laws().reconcile.required(covered)
                        {
                            FloorCheck::review(schema, &settled.indexes, &settled.rows, observes)?;
                        }
                        let shown = landing(view, tx, &settled.rows, source)?;
                        snapshot = Some(settled);
                        // Both branch and endpoint questions withhold the
                        // projection until their authored edges settle.
                        (derived.is_empty() && !unassignable).then_some(shown)
                    }
                    (Some(tx), None) => {
                        if let Some(families) = self.shared.families.get() {
                            families.check(tx, &tx.candidate(None)?, None, work)?;
                        }
                        None
                    }
                    (None, _) => None,
                };
                (
                    conflicts,
                    shown,
                    merged.map(|tx| (RefMove::Merge, tx.into_preview())),
                )
            }
        };
        if !up_to_date
            && conflicts.is_empty()
            && derived.is_empty()
            && !unassignable
            && let Some((_, candidate)) = &draft
        {
            schema.check_frozen_preview(
                head,
                candidate,
                fast_forward.then_some(&inputs.source_keys),
                |key| match views {
                    Some((into, from)) => ReadView::merge_choice_visible(&[into, from], key),
                    None => Ok(true),
                },
            )?;
        }
        // Disclosed landings judge protected changes inside landing_onto,
        // while both sides' disclosure decisions are available.
        if reader.is_none()
            && conflicts.is_empty()
            && !up_to_date
            && let Some((_, candidate)) = &draft
        {
            let production = root.reference(source)?.is_live().then_some(source_rows);
            if fast_forward {
                if production.is_none() {
                    worth_relational::check_preview_changes(
                        target,
                        &worth_relational::diff_rows(head, source_rows)?,
                        None,
                    )?;
                }
            } else {
                worth_relational::check_preview_changes(target, &candidate.changes()?, production)?;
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
                BranchMergePair { target, source },
                reader,
                (digest, resolutions),
                &inputs,
                blind,
                decisions,
            );
        }
        Ok(Reviewed {
            snapshot,
            landing: MergeLanding {
                target_head: into,
                bases: bases.clone(),
                preview: MergePreview {
                    proposal,
                    derived,
                    unassignable,
                    conflicts,
                    fast_forward,
                    up_to_date,
                },
                landed,
            },
            plan: (from, bases),
            inputs,
            draft,
            views,
            visible,
        })
    }
    /// [`Home::merged`] on a transaction begun on `merge`'s root.
    pub(super) fn merged_on(
        &self,
        merge: &Merge<'_>,
        resolutions: &Resolutions,
        planning: Planning<'_>,
    ) -> Result<MergePreviewOutcome, Error> {
        let (target, from) = merge.target;
        let mut tx = self.begin_on(merge.pass, merge.root.clone(), target, None)?;
        tx.set_advance(merge_advancing(from))?;
        tx.set_previewer(merge.observes.clone());
        let rehearsals = &self.shared.lanes.rehearsal;
        rehearsals.offer(&mut tx, merge.reader)?;
        let inputs = (merge.inputs, merge.carried);
        let decided = (resolutions, merge.blind);
        let merged = self.merged(tx, inputs, decided, planning, merge.work)?;
        if let MergePreviewOutcome::Ready(tx) = &merged {
            rehearsals.keep(tx, self.shared.config.memo.max_rehearsals);
        }
        Ok(merged)
    }
    /// Build the three-way draft and report row conflicts before law conflicts.
    /// When source coverage is stale, the trusted path checks the whole branch.
    pub(crate) fn merged(
        &self,
        mut tx: Tx,
        (inputs, carried): (&MergeInputs, InvariantSetDigest),
        decided: (&Resolutions, &BTreeSet<RowKey>),
        planning: Planning<'_>,
        work: &Work,
    ) -> Result<MergePreviewOutcome, Error> {
        let merged = self
            .merge_on(&mut tx, inputs, decided, planning)
            .and_then(|conflicts| {
                if conflicts.is_empty() && decided.0.has_derived_choices() {
                    tx.preview_derived_choices(decided.0, work)?;
                }
                Ok(conflicts)
            });
        let conflicts = match merged {
            Ok(merged) => merged,
            Err(refused) => {
                return Ok(MergePreviewOutcome::Blocked {
                    conflicts: law_conflicts(Err(refused))?,
                    disclosed: None,
                })
            }
        };
        if !conflicts.is_empty() {
            return Ok(MergePreviewOutcome::Blocked {
                conflicts,
                disclosed: None,
            });
        }
        if tx.previewer().is_none()
            && let Err(refused) = tx.review(carried, work)
        {
            return Ok(MergePreviewOutcome::Blocked {
                conflicts: law_conflicts(Err(refused))?,
                disclosed: None,
            });
        }
        // A signed merge still has its action stage before settlement.
        if tx.actor().is_some() {
            return Ok(MergePreviewOutcome::Ready(tx));
        }
        // The identified edges follow the merged rows, and the derived outputs (unique keys and
        // index projections among them) settle from them with the claims they move, before the
        // laws judge them, exactly as sealing the merge commit will.
        let checked = settle_unsealed(&mut tx, work).and_then(|()| tx.check(work));
        let broken = law_conflicts(checked)?;
        let Some(conflict) = broken.first() else {
            return Ok(MergePreviewOutcome::Ready(tx));
        };
        let entity = conflict.entity();
        let disclosed = match tx.previewer() {
            Some(observe) if tx.schema().emitted(entity.table()) => observe(
                entity,
                Observation::Field(PRESENCE, Some(tx.branch_draft())),
            )?
            .then_some(entity),
            _ => None,
        };
        Ok(MergePreviewOutcome::Blocked {
            conflicts: broken,
            disclosed,
        })
    }
}

/// A preview worked out on one root, with what readiness reads of it.
pub(super) struct Reviewed<'v> {
    pub(super) snapshot: Option<worth_relational::Snapshot>,
    pub(super) landing: MergeLanding,
    /// The source head, the merge bases and the plan's digest.
    pub(super) plan: (CommitId, Vec<CommitId>),
    pub(super) inputs: MergeInputs,
    /// How the merge would move the target and the rows it would leave
    /// there, every conflict the reader may not see kept on the target;
    /// `None` while a conflict it sees (or a law) blocks the merge.
    pub(super) draft: Option<(RefMove, Draft)>,
    /// The reader's views of the target and the source: the very views
    /// its answer is released through, so they hold what it read.
    pub(super) views: Option<&'v (ReadView, ReadView)>,
    /// The source's changed keys the reader reads (all, with no reader).
    pub(super) visible: BTreeSet<RowKey>,
}

/// What the merge `tx` holds would land on `view`'s head, as its audience would see it there.
fn landing(
    view: &ReadView,
    tx: &Tx,
    rows: &worth_relational::RowSpace,
    source: &ReadView,
) -> Result<Landing, Error> {
    let changes = tx.branch_draft().changes()?;
    let authored = changes.iter().filter(|change| change.phase == AUTHORED);
    let keys = authored.map(|change| change.key).collect();
    view.landing_onto(rows, source, keys)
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
            | Error::TopologicalRankCycle { owner: entity }
            | Error::IdentifiedEdge { entity, .. },
        ) => entity,
        Err(other) => return Err(other),
    };
    Ok(vec![MergeConflict::new(
        directory_key(entity),
        ConflictKind::Law,
    )])
}
