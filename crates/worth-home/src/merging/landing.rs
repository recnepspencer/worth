//! Fence both histories and publish the governed merge with its ref edits.
use super::merge_advancing;
use crate::{
    merge_inputs::Planning,
    merge_policy::{resolving, MergeEvidence},
    merge_touches::Writes,
    publish::Receipt,
    Error, Home, MergeOptions,
};
use std::{collections::BTreeSet, sync::Arc};
use worth_id::BranchId;
use worth_id::BranchMergePair;
use worth_merge::MergeAdvance;
use worth_relational::{
    admit, authors_of, MergeBranchOp, MergeSeal, Move, Reader, RefOp, RootDelta,
};
impl Home {
    pub(crate) fn merge_with(
        &self,
        target: BranchId,
        source: BranchId,
        options: &MergeOptions,
        note: Option<crate::CommitNote<'_>>,
        edits: Option<crate::proposal::Edits>,
    ) -> Result<Receipt, Error> {
        let stop = options.settlement.as_ref().map(|(_, token)| token.clone());
        if let Some(error) = stop
            .as_ref()
            .and_then(worth_exec::CancellationToken::stopped)
        {
            return Err(error.into());
        }
        let purpose = edits.as_ref().and_then(|e| e.reader.purpose());
        let previewed_by = match &edits {
            Some(edits) => Some(edits.reader),
            None => options.actor.map(Reader::new),
        };
        let mut edits = edits.filter(|e| {
            !e.effects.is_empty()
                || !e.edits.is_empty()
                || !e.expected.is_empty()
                || !e.commit_writes.is_empty()
        });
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
        let publication = crate::proposal::Publication::new(
            &options.intent,
            edits.as_ref(),
            crate::proposal::Route::Merge(None),
        );
        let (into, from, (advance, bases)) = self.plan(&root, target, source)?;
        if options
            .reviewed_heads
            .is_some_and(|heads| heads != (into, from))
        {
            return Err(Error::MergePlanChanged);
        }
        let (inputs, cached) = self.landing_inputs(
            &root,
            BranchMergePair { target, source },
            (into, from),
            &bases,
            options,
        )?;
        let (keys, source_rows) = (&inputs.source_keys, &inputs.source);
        let proposal = publication.proposal(
            root.home,
            BranchMergePair { target, source },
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
        let has_commit_writes = edits.as_ref().is_some_and(|e| !e.commit_writes.is_empty());
        if advance == MergeAdvance::UpToDate && !publication.composed() && !has_commit_writes {
            let mut limits = Default::default();
            self.admit_on_head(
                &root,
                BranchMergePair { target, source },
                (source_rows, keys, &inputs.authored),
                crate::merge_gate::HeadReview {
                    options,
                    advance: None,
                    proposal: &proposal,
                },
                &mut limits,
            )?;
            if let Some(edits) = &edits {
                edits.expected_stand(self, &root, target, &mut limits)?;
            }
            limits.stop = stop;
            return self.up_to_date(&pass, root, target, limits);
        }
        if advance == MergeAdvance::UpToDate
            && let Some(edits) = &mut edits
        {
            edits.at_current_head();
        }
        if advance == MergeAdvance::UpToDate
            || advance == MergeAdvance::FastForward
                && !self.lands_by_commit(
                    &root,
                    BranchMergePair { target, source },
                    &inputs,
                    keys,
                    &publication,
                )?
        {
            let schema = &self.shared.schema;
            if schema.has_floors() && !carried.covers(rules) {
                self.admit_on_head(
                    &root,
                    BranchMergePair { target, source },
                    (source_rows, keys, &inputs.authored),
                    crate::merge_gate::HeadReview {
                        options,
                        advance: None,
                        proposal: &proposal,
                    },
                    &mut Default::default(),
                )?;
            }
            let fenced = advance == MergeAdvance::FastForward
                && crate::reconcile::fast_forward_reconciled(
                    schema,
                    &root,
                    from,
                    carried,
                    options.settlement.clone(),
                )?;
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
                                BranchMergePair { target, source },
                                &inputs,
                                keys,
                                &publication,
                            )?
                    {
                        return Err(Error::HeadMoved {
                            branch: target,
                            heads: None,
                        });
                    }
                    if fence_source && now.reference(source)?.head != from {
                        return Err(Error::MergePlanChanged);
                    }
                    limits.stop.clone_from(&stop);
                    limits.publication = Some((target, options.actor));
                    let forward = advance == MergeAdvance::FastForward;
                    let judged = crate::merge_gate::HeadReview {
                        options,
                        advance: forward.then_some((bases.as_slice(), purpose)),
                        proposal: &proposal,
                    };
                    let spend = self.admit_on_head(
                        now,
                        BranchMergePair { target, source },
                        (source_rows, keys, &inputs.authored),
                        judged,
                        limits,
                    )?;
                    let mut writes = worth_relational::MergeReviewRow::deletions(
                        &now.home_rows,
                        BranchMergePair { target, source },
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
                        edits.compose(self, now, (target, Some(source)), limits, &mut delta)?;
                    }
                    Ok(Some((delta, None)))
                })
                .into_result();
        }
        // Unreadable manual fields escalate without evaluating their conditions.
        let blind = match options.actor {
            Some(actor) => {
                let pair = BranchMergePair { target, source };
                let views = self.views_of(&root, pair, Reader::new(actor))?;
                let head = &root.head(target)?.snapshot.rows;
                self.blind_keys(&views, (head, source_rows), &inputs.keys)?
            }
            None => BTreeSet::new(),
        };
        let mut tx = self.begin_tx(&pass, target, None)?;
        if fence_source && tx.opening_root().reference(source)?.head != from {
            return Err(Error::MergePlanChanged);
        }
        let chosen = &options.resolutions;
        if chosen.has_derived_choices()
            && let Some(reader) = previewed_by
        {
            let pair = BranchMergePair { target, source };
            let views = self.views_of(tx.opening_root(), pair, reader)?;
            chosen.require_disclosed([&views.0, &views.1])?;
        }
        if let Some((budget, token)) = &options.settlement {
            tx.limit_settlement(*budget, token.clone());
        }
        tx.set_advance(merge_advancing(from))?;
        let (rehearsals, head) = (&self.shared.lanes.rehearsal, tx.opening_ref());
        rehearsals.offer(&mut tx, previewed_by)?;
        let planning = match cached {
            Some((seen, plan)) if seen == blind && Arc::ptr_eq(&root, tx.opening_root()) => {
                Planning::Reuse(plan)
            }
            _ => Planning::Compute,
        };
        let result = self
            .merge_on(&mut tx, &inputs, (chosen, &blind), planning)
            .and_then(|conflicts| {
                if conflicts.is_empty() && chosen.has_derived_choices() {
                    tx.apply_derived_choices(chosen, self.shared.config.worker_pool().policy())?;
                }
                Ok(conflicts)
            });
        if tx.opening_ref().head != into {
            return Err(Error::HeadMoved {
                branch: target,
                heads: None,
            });
        }
        if !matches!(&result, Ok(conflicts) if conflicts.is_empty()) {
            // S8: whether conflicts remain, and how many, is told only to
            // an actor admitted to merge every row they and the merge touch.
            let judged = inputs.told_keys(&tx, &result)?;
            let source_ref = *tx.opening_root().reference(source)?;
            let reference = tx.opening_ref();
            self.admit_before_conflicts(
                &mut tx,
                crate::merge_gate::MergeRefs {
                    target: &reference,
                    source: &source_ref,
                },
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
            writes: Writes::landing(&tx, &inputs, &written, None)?,
            authors: authors_of(&root, proposal.subject(), &bases)?.0,
            proposal,
            resolving: resolving(&tx, source_rows)?,
        };
        let judged = (options, purpose);
        if let Some(admission) =
            self.admit_landing(&mut tx, source, &inputs, &written, judged, &evidence)?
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
                if let Some(reader) = previewed_by {
                    self.disclose_disputes(tx, reader, source, None)?;
                }
                let previous = written.len();
                let keys = tx.schema().admission_keys(tx.branch_draft())?;
                written.extend(keys.into_iter().filter(|key| !refreshed.contains(key)));
                if written.len() == previous {
                    return Ok(());
                }
                evidence.writes = Writes::landing(tx, &inputs, &written, None)?;
                self.admit_landing(tx, source, &inputs, &written, judged, &evidence)
                    .map(drop)
            },
        };
        let receipt = self
            .commit_with(&pass, tx, Some(merge), check)
            .into_result()?;
        rehearsals.landed(&head);
        Ok(receipt)
    }
}
