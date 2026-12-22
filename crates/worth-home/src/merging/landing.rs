//! Fence both histories and publish the governed merge with its ref edits.
use super::merge_advancing;
use std::collections::BTreeSet;
use std::sync::Arc;

use worth_id::BranchId;
use worth_merge::MergeAdvance;

use crate::merge_inputs::Planning;
use crate::merge_policy::{resolving, MergeEvidence};
use crate::merge_touches::Writes;
use crate::publish::Receipt;
use crate::Home;

use crate::Error;
use crate::MergeOptions;
use worth_relational::authors_of;

use worth_relational::Reader;
use worth_relational::RefOp;
use worth_relational::{admit, MergeBranchOp};
use worth_relational::{GateLanding, RefMove};
use worth_relational::{MergeSeal, Move, RootDelta};

impl Home {
    pub(crate) fn merge_with(
        &self,
        target: BranchId,
        source: BranchId,
        options: &MergeOptions,
        note: Option<crate::CommitNote<'_>>,
        edits: Option<crate::proposal::Edits>,
    ) -> Result<Receipt, Error> {
        let purpose = edits.as_ref().and_then(|e| e.reader.purpose());
        let mut edits = edits.filter(|e| !e.edits.is_empty() || !e.expected.is_empty());
        let pass = admit::<MergeBranchOp>(&self.shared.admission)?;
        let root = self.root()?;
        let rules = self.shared.schema.invariant_digest();
        let carried = root.reference(source)?.reconciled;
        // Only an unreviewed system operation may import a snapshot after
        // its source advances. An authenticated or reviewed publication
        // always rechecks the source, including after the caller's note.
        let fence_source = options.actor.is_some()
            || options.expected.is_some()
            || edits.is_some()
            || self.shared.schema.has_floors();
        let publication = crate::proposal::Publication::new(&options.intent, edits.as_ref(), false);
        let (into, from, (advance, bases)) = self.plan(&root, target, source)?;
        if options
            .reviewed_heads
            .is_some_and(|heads| heads != (into, from))
        {
            return Err(Error::MergePlanChanged);
        }
        let (inputs, cached) =
            self.landing_inputs(&root, (target, source), (into, from), &bases, options)?;
        let (keys, source_rows) = (&inputs.source_keys, &inputs.source);
        let proposal = publication.proposal(
            root.home,
            (target, source),
            (into, from),
            &options.resolutions,
            Some((&bases, &root.head(target)?.snapshot.rows, keys)),
        )?;
        let digest = proposal.digest();
        if (options.intent.source_pinned && options.expected.is_none())
            || options.expected.is_some_and(|expected| expected != digest)
        {
            return Err(Error::MergePlanChanged);
        }
        if advance == MergeAdvance::UpToDate && !publication.composed() {
            let mut limits = Default::default();
            self.admit_on_head(
                &root,
                (target, source),
                (source_rows, keys),
                (options, None, &proposal),
                &mut limits,
            )?;
            if let Some(edits) = &edits {
                edits.expected_stand(self, &root, target, &mut limits)?;
            }
            return self.up_to_date(&pass, root, target, limits);
        }
        if advance == MergeAdvance::UpToDate
            && let Some(edits) = &mut edits
        {
            edits.at_current_head();
        }
        let landing = GateLanding {
            target,
            movement: RefMove::FastForward,
            actor: options.actor,
            source_head: Some(from),
            bases: bases.clone(),
            edits: publication.edits.clone(),
        };
        if advance == MergeAdvance::UpToDate
            || advance == MergeAdvance::FastForward
                && !self.lands_by_commit(&root, (target, source), &inputs, keys, &publication)?
        {
            let schema = &self.shared.schema;
            if schema.has_floors() && !carried.covers(rules) {
                self.admit_on_head(
                    &root,
                    (target, source),
                    (source_rows, keys),
                    (options, None, &proposal),
                    &mut Default::default(),
                )?;
            }
            let fenced = advance == MergeAdvance::FastForward
                && crate::reconcile::fast_forward_reconciled(schema, &root, from, carried)?;
            let reconciled = if fenced { rules } else { carried };
            let mut branches = vec![target, source];
            if let Some(edits) = &edits {
                branches = edits.lanes(branches);
            }
            let lanes = self.lanes(&branches)?;
            return self
                .publish(&pass, lanes, |now, limits| {
                    // Recheck whether the latest policy needs a commit for approvals.
                    if now.reference(target)?.head != into
                        || advance != MergeAdvance::UpToDate
                            && self.lands_by_commit(
                                now,
                                (target, source),
                                &inputs,
                                keys,
                                &publication,
                            )?
                    {
                        return Err(Error::HeadMoved { branch: target });
                    }
                    if fence_source && now.reference(source)?.head != from {
                        return Err(Error::MergePlanChanged);
                    }
                    let forward = advance == MergeAdvance::FastForward;
                    let judged = (options, forward.then_some((&landing, purpose)), &proposal);
                    let spend = self.admit_on_head(
                        now,
                        (target, source),
                        (source_rows, keys),
                        judged,
                        limits,
                    )?;
                    let mut writes = worth_relational::MergeReviewRow::deletions(
                        &now.home_rows,
                        (target, source),
                    )?;
                    writes.extend(spend);
                    let ops = forward
                        .then_some(RefOp::MoveRef {
                            branch: target,
                            movement: Move::FastForward {
                                source,
                                to: from,
                                reconciled,
                            },
                        })
                        .into_iter()
                        .collect();
                    let mut delta = RootDelta::transaction(ops, writes);
                    if let Some(edits) = &edits {
                        edits.compose(self, now, target, limits, &mut delta)?;
                    }
                    Ok(Some((delta, None)))
                })
                .into_result();
        }
        // Unreadable manual fields escalate without evaluating their conditions.
        let blind = match options.actor {
            Some(actor) => {
                let views = self.views_of(&root, (target, source), Reader::new(actor))?;
                let head = &root.head(target)?.snapshot.rows;
                self.blind_keys(&views, (head, source_rows), &inputs.keys)?
            }
            None => BTreeSet::new(),
        };
        let mut tx = self.begin_tx(&pass, target, None)?;
        if fence_source && tx.opening_root().reference(source)?.head != from {
            return Err(Error::MergePlanChanged);
        }
        tx.set_gate_purpose(purpose);
        tx.set_advance(merge_advancing(from));
        let planning = match cached {
            Some((seen, plan)) if seen == blind && Arc::ptr_eq(&root, tx.opening_root()) => {
                Planning::Reuse(plan)
            }
            _ => Planning::Compute,
        };
        let result = self.merge_on(&mut tx, &inputs, (&options.resolutions, &blind), planning);
        if tx.opening_ref().head != into {
            return Err(Error::HeadMoved { branch: target });
        }
        if !matches!(&result, Ok(conflicts) if conflicts.is_empty()) {
            // S8: whether conflicts remain, and how many, is told only to
            // an actor admitted to merge every row they and the merge touch.
            let judged = inputs.told_keys(&tx, &result)?;
            let source_ref = *tx.opening_root().reference(source)?;
            let reference = tx.opening_ref();
            self.admit_before_conflicts(
                &mut tx,
                (&reference, &source_ref),
                &inputs,
                &judged,
                options.actor,
            )?;
            return Err(Error::MergeConflicts {
                conflicts: result?.len(),
            });
        }
        let (mut written, mut restamped) = inputs.landing_keys(&tx)?;
        let mut evidence = MergeEvidence {
            writes: Writes::landing(&tx, &inputs, &written)?,
            authors: authors_of(&root, proposal.subject(), &bases)?.0,
            proposal,
            resolving: resolving(&tx, source_rows)?,
        };
        if let Some(admission) =
            self.admit_landing(&mut tx, source, &inputs, &written, options, &evidence)?
        {
            let actor = options.actor.ok_or(Error::Schema("missing merge actor"))?;
            tx.spend_fresh_auth(actor, evidence.proposal.intent(), admission)?;
        }
        tx.record_landing(from, bases, publication.edits.clone());
        crate::merge_touches::note_landing(&mut tx, note, &mut restamped)?;
        tx.reconcile(carried)?;
        use crate::publish::group::FenceCheck;
        let check = FenceCheck::Merge {
            source,
            head: fence_source.then_some(from),
            edits,
        };
        // A line may survive on both heads and retract only on the landing.
        // Judge the expanded set together so every approval still counts.
        let merge = MergeSeal::Branch {
            source,
            restamped,
            readmit: &mut |tx, refreshed| {
                let previous = written.len();
                let keys = tx.schema().admission_keys(tx.branch_draft())?;
                written.extend(keys.into_iter().filter(|key| !refreshed.contains(key)));
                if written.len() == previous {
                    return Ok(());
                }
                evidence.writes = Writes::landing(tx, &inputs, &written)?;
                self.admit_landing(tx, source, &inputs, &written, options, &evidence)
                    .map(drop)
            },
        };
        self.commit_with(&pass, tx, Some(merge), check)
            .into_result()
    }
}
