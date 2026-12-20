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

use super::proposal::Publication;
use worth_id::{BranchId, CommitId};
use worth_merge::MergeAdvance;

use super::blind::{observing, Blocked, Merge};
use super::merge_inputs::{merge_inputs, written, MergeInputs, Planning};
use super::merging::{merge_advancing, MergePreview};
use super::reconcile::fast_forward_reconciled;
use super::Home;
use crate::Error;
use worth_relational::RefMove;
use worth_relational::Transition;
use worth_relational::{admit, GatePass, PreviewMergeOp};
use worth_relational::{directory_key, Draft, RowKey, AUTHORED, PRESENCE};
use worth_relational::{follow_identified_edges, settle_unsealed, DbRoot, Tx};
use worth_relational::{ConflictKind, MergeConflict, Resolutions};
use worth_relational::{FloorCheck, InvariantSetDigest, Observation};
use worth_relational::{Landing, ReadView, Reader};

/// What merging would do now and, when it would land, what it would land
/// as one principal may observe it.
// v2-guard: plain-data
#[derive(Clone, Debug)]
pub struct MergeLanding {
    /// The plan as asked: its digest seals the resolutions given. Its
    /// conflicts are only those on entities the principal may read on the
    /// target or the source.
    pub preview: MergePreview,
    /// Exact even for a source-pinned approval.
    pub target_head: CommitId,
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
        let reviewed = self.reviewed(
            &pass,
            &root,
            (target, source),
            (resolutions, &Publication::default()),
            None,
        )?;
        Ok(reviewed.landing.preview)
    }

    /// The preview of merging `source` into `target` on `root`, worked out
    /// for `reader` when one is given: only what it may read decides the
    /// conflicts it is told of, whether the merge fast-forwards, and what
    /// it would land — every manual condition on a row it may not read
    /// escalates unjudged, and every conflict it may not see is kept on the
    /// target — so its answer is a function of what it may see alone.
    pub(super) fn reviewed<'v>(
        &self,
        pass: &GatePass<PreviewMergeOp>,
        root: &Arc<DbRoot>,
        (target, source): (BranchId, BranchId),
        (resolutions, publication): (&Resolutions, &Publication),
        seen: Option<(Reader, &'v (ReadView, ReadView))>,
    ) -> Result<Reviewed<'v>, Error> {
        let (into, from, (advance, bases)) = self.plan(root, target, source)?;
        let up_to_date = advance == MergeAdvance::UpToDate;
        let inputs = merge_inputs(root, (into, from), &bases)?;
        let head = &root.head(target)?.snapshot.rows;
        let source_rows = &root.commit(from)?.snapshot.rows;
        let reader = seen.map(|(reader, _)| reader);
        let views = seen.map(|(_, views)| views);
        let (visible, blind) = match &views {
            Some(views) => (
                self.visible_keys(views, (head, source_rows), &inputs.source_keys)?,
                self.blind_keys(views, (head, source_rows), &inputs.keys)?,
            ),
            None => (inputs.source_keys.clone(), BTreeSet::new()),
        };
        let proposal = publication.proposal(
            root.home,
            (target, source),
            (into, from),
            resolutions,
            Some((&bases, head, &visible)),
        )?;
        let digest = proposal.digest();
        // A history that fast-forwards still lands a merge commit when the
        // target's policy needs one to record the merge's approvals on, or
        // a manual field needs one to decide it — as far as the reader sees.
        let fast_forward = advance == MergeAdvance::FastForward
            && !self.lands_by_commit(root, (target, source), &inputs, &visible, publication)?;
        let schema = &self.shared.schema;
        let carried = root.reference(source)?.reconciled;
        let covered = carried.covers(schema.invariant_digest());
        let observer = views
            .as_ref()
            .map(|views| observing(views, (head, source_rows)))
            .transpose()?;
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
                    None => drop(fast_forward_reconciled(schema, root, from, carried)?),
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
                    root,
                    target: (target, from),
                    inputs: &inputs,
                    carried,
                    blind: &blind,
                    observes: observer,
                };
                let (conflicts, merged) = match (
                    self.merged_on(&merge, resolutions, Planning::Capture(&mut captured))?,
                    &views,
                ) {
                    (Ok(tx), _) => (Vec::new(), Some(tx)),
                    (Err((conflicts, _)), None) => (conflicts, None),
                    (Err(conflicts), Some(views)) => {
                        captured = None;
                        self.unseen_kept(&merge, resolutions, conflicts, views)?
                    }
                };
                let shown = match (&merged, &views) {
                    (Some(tx), Some((view, source))) => {
                        let settled = tx.candidate(None)?;
                        if let Some(observes) = merge.observes.as_ref()
                            && schema.has_floors()
                            && tx.transition().laws().reconcile.required(covered)
                        {
                            FloorCheck::review(schema, &settled.indexes, &settled.rows, observes)?;
                        }
                        let shown = landing(view, tx, &settled.rows, source)?;
                        snapshot = Some(settled);
                        Some(shown)
                    }
                    _ => None,
                };
                (
                    conflicts,
                    shown,
                    merged.map(|tx| (RefMove::Merge, tx.into_preview())),
                )
            }
        };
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
                (target, source),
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
                preview: MergePreview {
                    proposal,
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

    /// The heads of `target` and `source` on `root`, how merging moves the
    /// target with their merge bases, and the digest of the plan
    /// `resolutions` make.
    pub(super) fn plan(
        &self,
        root: &DbRoot,
        target: BranchId,
        source: BranchId,
    ) -> Result<Planned, Error> {
        let (into, from) = (root.reference(target)?.head, root.reference(source)?.head);
        let (advance, bases) = root.graph.advance(into, from)?;
        Ok((into, from, (advance, bases)))
    }

    /// [`Home::merged`] on a transaction begun on `merge`'s root.
    pub(super) fn merged_on(
        &self,
        merge: &Merge<'_>,
        resolutions: &Resolutions,
        planning: Planning<'_>,
    ) -> Result<Result<Tx, Blocked>, Error> {
        let (target, from) = merge.target;
        let mut tx = self.begin_on(merge.pass, merge.root.clone(), target, None)?;
        tx.set_advance(merge_advancing(from));
        tx.set_previewer(merge.observes.clone());
        let inputs = (merge.inputs, merge.carried);
        self.merged(tx, inputs, (resolutions, merge.blind), planning)
    }

    /// The transaction holding the three-way merge of `inputs` onto the
    /// begun `tx`, or the conflicts it would meet: its row conflicts, else
    /// the law or row rule its merged rows break — the unique claims the
    /// merge moves included — as one [`ConflictKind::Law`] conflict at the
    /// entity refused. Trusted, it is judged as the merge commit is: over
    /// the whole branch when the source rows' stamp `carried` is stale.
    fn merged(
        &self,
        mut tx: Tx,
        (inputs, carried): (&MergeInputs, InvariantSetDigest),
        decided: (&Resolutions, &BTreeSet<RowKey>),
        planning: Planning<'_>,
    ) -> Result<Result<Tx, Blocked>, Error> {
        let conflicts = match self.merge_on(&mut tx, inputs, decided, planning) {
            Ok(merged) => merged,
            Err(refused) => return Ok(Err((law_conflicts(Err(refused))?, None))),
        };
        if !conflicts.is_empty() {
            return Ok(Err((conflicts, None)));
        }
        if tx.previewer().is_none()
            && let Err(refused) = tx.reconcile(carried)
        {
            return Ok(Err((law_conflicts(Err(refused))?, None)));
        }
        // The identified edges follow the merged rows, and the derived
        // outputs (unique keys and index projections among them) settle
        // from them with the claims they move, before the laws judge them,
        // exactly as sealing the merge commit will.
        let workers = self.shared.config.workers;
        let checked = follow_identified_edges(&mut tx)
            .and_then(|()| settle_unsealed(&mut tx, workers))
            .and_then(|()| tx.check(None));
        let broken = law_conflicts(checked)?;
        let Some(conflict) = broken.first() else {
            return Ok(Ok(tx));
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
        Ok(Err((broken, disclosed)))
    }
}

/// A planned merge: the target and source heads, how the target moves
/// with the merge bases, and the plan's digest.
pub(super) type Planned = (CommitId, CommitId, (MergeAdvance, Vec<CommitId>));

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

/// What the merge `tx` holds would land on `view`'s head, as its audience
/// would see it there.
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
            | Error::IdentifiedEdge { entity, .. },
        ) => entity,
        Err(other) => return Err(other),
    };
    Ok(vec![MergeConflict::new(
        directory_key(entity),
        ConflictKind::Law,
    )])
}
