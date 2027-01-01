//! A reviewed merge keeps its unspent transaction private until joint admission.
use crate::merge_inputs::{merge_inputs, MergeInputs, Planning};
use crate::merge_policy::{resolving, MergeEvidence};
use crate::merge_touches::Writes;
use crate::proposal::{Edits, Operation, Route, Terms};
use crate::{
    ApprovalProposal, BranchIntent, CommitPreview, Error, Home, MergeOptions, RefTransaction,
    ReleaseFence,
};
use std::{collections::BTreeSet, sync::Arc};
use worth_authz::{FreshAuthAdmission, FreshAuthProof};
use worth_id::{BranchMergePair, Derivation, Domain};
use worth_relational::{
    admit, authors_of, settle_unsealed, ActionPlan, BranchSharingRow, DbRoot, MergeBranchOp,
    MergeSeal, ReadView, Reader, RowKey, Snapshot, StoredCell, Tx,
};
use worth_value::encode_column;
fn disclose(views: &(ReadView, ReadView)) -> Result<(), Error> {
    for view in [&views.0, &views.1] {
        if !view.has_unrestricted_read_disclosure(true)? {
            return Err(Error::ReleaseUnavailable);
        }
    }
    Ok(())
}
impl Terms {
    pub fn check(&self, basis: [u8; 32], views: &(ReadView, ReadView)) -> Result<(), Error> {
        disclose(views)?;
        if self.basis != basis {
            return Err(Error::MergePlanChanged);
        }
        Ok(())
    }
}
impl Home {
    pub(crate) fn review_basis(
        &self,
        root: &DbRoot,
        pair: BranchMergePair,
    ) -> Result<[u8; 32], Error> {
        let mut h = Derivation::new(Domain::MergePlan)
            .framed(b"review")
            .fixed(&root.home.to_bytes())
            .u64(root.incarnation.get())
            .fixed(&self.schema().invariant_digest().to_bytes());
        for branch in [pair.target, pair.source] {
            let r = root.reference(branch)?;
            h = h
                .u64(branch.get())
                .fixed(&r.head.to_bytes())
                .u64(r.movement_generation)
                .u64(u64::from(r.is_speculative()))
                .u64(u64::from(r.sharing == worth_relational::Sharing::Private))
                .u64(BranchSharingRow::of(r.sharing.protection()).bits())
                .u64(BranchSharingRow::of(root.protection(branch)?).bits());
        }
        Ok(h.finish())
    }
}
/// No user callback or vote can modify the retained candidate.
pub struct SignedPlan {
    draft: Tx,
    proposed: Snapshot,
    proposal: ApprovalProposal,
    edits: Edits,
    inputs: MergeInputs,
    writes: Writes,
    keys: BTreeSet<RowKey>,
    restamped: Vec<(RowKey, Option<StoredCell>)>,
    settlement: [u8; 32],
    ticket: [u8; 32],
}
fn commitment(tx: &Tx) -> Result<[u8; 32], Error> {
    let mut hash = Derivation::new(Domain::MergePlan).framed(b"settled");
    for change in tx.branch_draft().changes()?.iter() {
        hash = hash
            .framed(encode_column(&change.key)?.as_bytes())
            .framed(encode_column(&change.after)?.as_bytes());
    }
    Ok(hash.finish())
}
impl RefTransaction<'_> {
    pub fn plan_signed<E: From<Error> + From<worth_value::Error>>(
        self,
        (shown, choices): (&ApprovalProposal, &worth_relational::Resolutions),
        intent: &BranchIntent,
        action: ActionPlan,
        ticket: [u8; 32],
        work: &worth_exec::Work,
        draft: impl FnOnce(&mut Tx, &ReadView) -> Result<(), E>,
    ) -> Result<SignedPlan, E> {
        let (BranchMergePair { target, source }, from) = shown.merge_source()?;
        let Operation::Branch(p, _) = &shown.operation else {
            return Err(Error::MergePlanChanged.into());
        };
        let home = self.home;
        let reader = self.asked.reader;
        let who = reader.principal();
        let pair = BranchMergePair { target, source };
        let pass = admit::<MergeBranchOp>(&home.shared.admission)?;
        let root = home.root()?;
        let views = home.views_of(&root, pair, reader)?;
        home.release_after(ReleaseFence::Views(&[&views.0, &views.1]), None, || {
            disclose(&views)?;
            let basis = home.review_basis(&root, pair)?;
            if self.branch != target
                || target == source
                || intent.source_pinned
                || !matches!(p.route,Route::Merge(Some(b)) if b==basis)
                || !root.reference(target)?.is_live()
                || root.reference(target)?.is_speculative()
                || root.reference(source)?.is_speculative()
            {
                return Err(Error::MergePlanChanged.into());
            }
            let (into, head, (advance, bases)) = home.plan(&root, target, source)?;
            if from != head || advance == worth_merge::MergeAdvance::UpToDate {
                return Err(Error::MergePlanChanged.into());
            }
            self.check_review(shown, intent, (into, from), work)?;
            let inputs = merge_inputs(&root, (into, from), &bases)?;
            let mut tx = home.begin_on(&pass, root.clone(), target, Some(reader))?;
            tx.set_advance(crate::merging::merge_advancing(from))?;
            (home.shared.lanes.rehearsal).offer(&mut tx, Some(reader))?;
            let super::blind::MergePreviewOutcome::Ready(mut tx) = home.merged(
                tx,
                (&inputs, root.reference(source)?.reconciled),
                (choices, &BTreeSet::new()),
                Planning::Compute,
                work,
            )?
            else {
                return Err(Error::MergePlanChanged.into());
            };
            let (mut keys, mut restamped) = inputs.landing_keys(&tx)?;
            home.admit_before_conflicts(
                &mut tx,
                crate::merge_gate::MergeRefs {
                    target: root.reference(target)?,
                    source: root.reference(source)?,
                },
                &inputs,
                &keys,
                Some(who),
            )?;
            tx.record_landing(from, bases.clone(), p.edits.clone());
            let view = tx.view()?.merged_view(tx.candidate(None)?)?;
            tx.edit_draft().begin_stage();
            draft(&mut tx, &view)?;
            let attempted = tx.finish_signed_action()?;
            restamped.retain(|(k, _)| !attempted.contains_key(k));
            let mut hash = Derivation::new(Domain::MergePlan)
                .fixed(&who.to_le_bytes())
                .fixed(&ticket)
                .u64(reader.purpose().map_or(0, |p| u64::from(p.get()) + 1))
                .u64(u64::from(action.rule().id().get()))
                .fixed(&views.0.posture()?.bytes())
                .fixed(&views.1.posture()?.bytes())
                .u64(worth_id::usize_to_u64(bases.len()));
            for id in &bases {
                hash = hash.fixed(&id.to_bytes())
            }
            hash = hash.u64(worth_id::usize_to_u64(attempted.len()));
            let mut changed = false;
            let mut aspects = BTreeSet::new();
            for (key, before) in attempted {
                let after = tx.branch_draft().peek(&key)?;
                hash = hash
                    .framed(encode_column(&key)?.as_bytes())
                    .framed(encode_column(&before)?.as_bytes())
                    .framed(encode_column(&after)?.as_bytes());
                changed |= before != after;
                if key.bundled() {
                    aspects.insert(key.aspect());
                }
                keys.insert(key);
            }
            if !changed {
                return Err(Error::Schema("empty sign-off").into());
            }
            let mut trial = home.begin_on(&pass, root.clone(), target, Some(reader))?;
            trial.resume_merge(&tx)?;
            settle_unsealed(&mut trial, work)?;
            trial.check(work)?;
            let settlement = commitment(&trial)?;
            // Preparing settles these same rows again, on this same nonce.
            if let Some(rehearsal) = trial.rehearsal() {
                tx.offer(rehearsal.clone());
            }
            let proposed = trial.candidate(None)?;
            keys.extend(
                home.schema()
                    .admission_keys(trial.branch_draft())?
                    .into_iter()
                    .filter(|k| !restamped.iter().any(|(r, _)| r == k)),
            );
            let writes = Writes::landing(&trial, &inputs, &keys, Some(&proposed.rows))?;
            let terms = Terms {
                basis,
                reader,
                effect: hash.fixed(&settlement).finish(),
                aspects,
                touched: writes.touched(),
            };
            let mut publication = p.clone();
            publication.route = Route::Signed(action, Arc::new(terms));
            let proposal = publication.proposal(root.home, pair, (into, from), choices, None)?;
            Ok(SignedPlan {
                draft: tx,
                proposed,
                proposal,
                edits: self.asked,
                inputs,
                keys,
                writes,
                restamped,
                settlement,
                ticket,
            })
        })
    }
}
impl SignedPlan {
    pub fn proposal(&self) -> &ApprovalProposal {
        &self.proposal
    }
    pub fn inspect(&self, home: &Home, reader: Reader) -> Result<CommitPreview, Error> {
        let root = home.root()?;
        let (BranchMergePair { target, source }, _) = self.proposal.merge_source()?;
        let pair = BranchMergePair { target, source };
        self.terms()?.check(
            home.review_basis(&root, pair)?,
            &home.views_of(&root, pair, reader)?,
        )?;
        Ok(CommitPreview::merge(
            home,
            &root,
            pair,
            reader,
            self.proposed.clone(),
            home.blobs().overlay(),
        ))
    }
    fn terms(&self) -> Result<&Terms, Error> {
        self.proposal
            .publication()?
            .signed()
            .ok_or(Error::StalePlan(
                worth_relational::StalePlanReason::EvidenceChanged,
            ))
    }
    pub fn prepare<E: From<Error>>(
        &self,
        home: &Home,
        claim: crate::keyed::SignedClaim,
        proof: Option<&FreshAuthProof>,
        fence: impl FnOnce(&mut Tx) -> Result<Option<FreshAuthAdmission>, E>,
    ) -> Result<CommitPreview, E> {
        let pass = admit::<MergeBranchOp>(&home.shared.admission)?;
        let (BranchMergePair { target, source }, _) = self.proposal.merge_source()?;
        let terms = self.terms()?;
        let who = terms.reader.principal();
        let mut tx = home.begin_tx(&pass, target, Some(terms.reader))?;
        let root = tx.opening_root().clone();
        let pair = BranchMergePair { target, source };
        terms.check(
            home.review_basis(&root, pair)?,
            &home.views_of(&root, pair, terms.reader)?,
        )?;
        tx.resume_merge(&self.draft)?;
        let declared = fence(&mut tx)?;
        let p = self.proposal.publication()?;
        let options = MergeOptions {
            intent: p.terms.clone(),
            proof,
            actor: Some(who),
            ..Default::default()
        };
        let evidence = MergeEvidence {
            writes: self.writes.clone(),
            proposal: self.proposal.clone(),
            authors: authors_of(&root, self.proposal.subject(), &self.inputs.base_ids)?.0,
            resolving: resolving(&tx, &self.inputs.source)?,
        };
        let judged = (&options, terms.reader.purpose());
        let step =
            home.admit_landing(&mut tx, source, &self.inputs, &self.keys, judged, &evidence)?;
        if let Some(a) = declared {
            tx.spend_fresh_auth(who, self.proposal.intent(), a)?;
        }
        crate::branch_action::spend_step(&mut tx, who, &self.proposal, declared, step)?;
        tx.spend_signed_merge(
            source,
            p.action()
                .ok_or(Error::StalePlan(
                    worth_relational::StalePlanReason::EvidenceChanged,
                ))?
                .signed(self.proposal.digest().to_bytes()),
        )?;
        let hold = claim.record(&mut tx, self.ticket, self.proposal.digest())?;
        let merge = MergeSeal::Branch {
            source,
            restamped: self.restamped.clone(),
            readmit: &mut |tx, _| {
                if commitment(tx)? != self.settlement {
                    return Err(Error::MergePlanChanged);
                }
                home.admit_landing(tx, source, &self.inputs, &self.keys, judged, &evidence)
                    .map(drop)
            },
        };
        home.preview_signed(&pass, tx, merge, (source, self.edits.clone(), hold))
            .map_err(E::from)
    }
}
