//! Merge conflict review state and landing logic.

use std::sync::{Arc, OnceLock, Weak};

use worth_authz::{Ability, ApprovalSubject};
use worth_home::ReleaseFence;
use worth_id::{BranchId, BranchMergePair, CommitId, HomeId};
use worth_query_decl::WorthProgram;
use worth_relational::{
    Error::MergePlanChanged, MergeConflict as RawConflict, ReadView, Reader, Resolutions, Side,
};

use super::super::conflict::{Disputes, Entry};
use super::super::{Approval, Conflict, LandingOutcome, Resolution};
use super::wrap_merge;
use crate::home::{ApprovalReadiness, Core};
use crate::read::{ReadHead, WorldRead};
use crate::{ApprovalProposal, Error};

#[derive(Clone, Default)]
pub(in crate::session) struct Prerequisites {
    pub rows: Vec<RawConflict>,
    pub derived: Vec<worth_relational::DerivedDispute>,
}

pub(in crate::session) struct MergeBinding {
    pub(in crate::session) origin: ApprovalProposal,
    pub target_head: CommitId,
    pub bases: Vec<CommitId>,
    pub reader: Reader,
    pub home: HomeId,
    pub disputes: Disputes,
    pub prerequisites: Prerequisites,
}

impl MergeBinding {
    pub fn rows(&self) -> impl Iterator<Item = &RawConflict> {
        self.prerequisites
            .rows
            .iter()
            .chain(self.disputes.raw_rows.iter())
    }

    pub fn branches(&self) -> Result<(BranchMergePair, CommitId), Error> {
        match self.origin.inner().subject() {
            ApprovalSubject::BranchSource {
                target,
                source,
                source_head,
                ..
            } => Ok((BranchMergePair { target, source }, source_head)),
            _ => Err(MergePlanChanged.into()),
        }
    }
}

#[derive(Clone)]
struct Seal {
    proposal: ApprovalProposal,
    readiness: ApprovalReadiness,
}

pub(in crate::session) struct MergeState<P: WorthProgram> {
    core: Weak<Core>,
    pub(in crate::session) binding: Arc<MergeBinding>,
    pub(in crate::session) intent: crate::BranchIntent,
    pub(in crate::session) choices: Resolutions,
    pub(in crate::session) fast_forward: bool,
    pub(in crate::session) up_to_date: bool,
    pub(in crate::session) has_landed: bool,
    seal: OnceLock<Seal>,
    pub(in crate::session) signing: Option<Arc<super::super::signed::Signing<P>>>,
    pub(in crate::session) ticket: Option<[u8; 32]>,
}

impl<P: WorthProgram> Clone for MergeState<P> {
    fn clone(&self) -> Self {
        Self {
            core: self.core.clone(),
            binding: self.binding.clone(),
            intent: self.intent.clone(),
            choices: self.choices.clone(),
            fast_forward: self.fast_forward,
            up_to_date: self.up_to_date,
            has_landed: self.has_landed,
            seal: self.seal.clone(),
            signing: self.signing.clone(),
            ticket: self.ticket,
        }
    }
}

impl<P: WorthProgram> MergeState<P> {
    pub(in crate::session) fn core(&self) -> Result<Arc<Core>, Error> {
        self.core.upgrade().ok_or_else(|| MergePlanChanged.into())
    }

    pub(in crate::session) fn source(&self) -> Result<BranchId, Error> {
        Ok(self.binding.branches()?.0.source)
    }

    // A choice may be tentative and violate an invariant until the next edit.
    // Keep issued conflicts stable, but never offer a seal from a prior choice.
    fn sealed(&self) -> Result<&Seal, Error> {
        if let Some(seal) = self.seal.get() {
            return Ok(seal);
        }
        let core = self.core()?;
        let (landing, readiness) = core.rel.refresh_merge(
            self.binding.origin.inner(),
            self.binding.reader,
            &self.choices,
            &core.review_work(),
        )?;
        let proposal = ApprovalProposal::new(landing.preview.proposal);
        if landing.target_head != self.binding.target_head
            || proposal.inner().subject() != self.binding.origin.inner().subject()
        {
            return Err(MergePlanChanged.into());
        }
        Ok(self.seal.get_or_init(|| Seal {
            proposal,
            readiness: ApprovalReadiness::new(readiness),
        }))
    }

    pub(in crate::session) fn proposal(&self) -> Result<&ApprovalProposal, Error> {
        Ok(&self.sealed()?.proposal)
    }

    pub(in crate::session) fn readiness(&self) -> Result<&ApprovalReadiness, Error> {
        Ok(&self.sealed()?.readiness)
    }

    pub(in crate::session) fn heads(&self) -> Result<(CommitId, CommitId), Error> {
        Ok((self.binding.target_head, self.binding.branches()?.1))
    }

    pub(in crate::session) fn prerequisites(&self) -> Prerequisites {
        let b = &self.binding;
        Prerequisites {
            rows: b
                .rows()
                .filter(|row| self.choices.choice(&row.row_key()).is_some())
                .copied()
                .collect(),
            derived: b
                .prerequisites
                .derived
                .iter()
                .chain(b.disputes.raw_derived.iter())
                .filter(|d| self.choices.derived_choice(d).is_some())
                .copied()
                .collect(),
        }
    }

    pub(in crate::session) fn check(
        &self,
        home: HomeId,
        reader: Reader,
        pair: BranchMergePair,
    ) -> Result<(CommitId, CommitId), Error> {
        let (bound, from) = self.binding.branches()?;
        if self.binding.home != home || self.binding.reader != reader || pair != bound {
            return Err(MergePlanChanged.into());
        }
        Ok((self.binding.target_head, from))
    }

    pub(super) fn resolve(&mut self, conflict: &Conflict, choice: Resolution) -> Result<(), Error> {
        self.choose(conflict, choice)?;
        self.invalidate_seal();
        Ok(())
    }

    pub(super) fn invalidate_seal(&mut self) {
        self.seal.take();
    }

    fn choose(&mut self, conflict: &Conflict, choice: Resolution) -> Result<(), Error> {
        let entry = self.binding.disputes.lookup(conflict)?.clone();
        match (entry, choice) {
            (Entry::Row(raw), Resolution::Side(side)) => {
                self.admit(&[&raw], None)?;
                self.choices.choose(&raw, side);
                Ok(())
            }
            (Entry::Lifecycle(rows), Resolution::Side(side)) => {
                let refs: Vec<&RawConflict> = rows.iter().collect();
                self.admit(&refs, None)?;
                for row in &rows {
                    self.choices.choose(row, side);
                }
                Ok(())
            }
            (Entry::Derived(dispute), Resolution::Derived(dir)) => {
                self.admit(&[], Some(&dispute))?;
                self.choices.choose_derived(dispute, dir)?;
                Ok(())
            }
            (Entry::Derived(dispute), Resolution::Side(side)) => {
                self.admit(&[], Some(&dispute))?;
                self.choices.choose_derived(dispute, side.into())?;
                Ok(())
            }
            (Entry::Policy(_), _) => Err(Error::unsupported(
                "conflict",
                "policy conflicts cannot be resolved by side selection",
            )),
            (Entry::Row(_) | Entry::Lifecycle(_), Resolution::Derived(_)) => {
                Err(Error::unsupported(
                    "conflict",
                    "row and lifecycle conflicts require a Side resolution",
                ))
            }
        }
    }

    pub(super) fn chosen(&self, conflict: &Conflict) -> Result<Option<Resolution>, Error> {
        let entry = self.binding.disputes.lookup(conflict)?;
        match entry {
            Entry::Row(raw) => Ok(self.chosen_rows(&[raw])?.map(Resolution::Side)),
            Entry::Lifecycle(rows) => {
                let refs: Vec<&RawConflict> = rows.iter().collect();
                Ok(self.chosen_rows(&refs)?.map(Resolution::Side))
            }
            Entry::Derived(dispute) => self.with_views(None, |views, _| {
                Ok(if dispute.visible(&views)? {
                    self.choices
                        .derived_choice(dispute)
                        .map(Resolution::Derived)
                } else {
                    None
                })
            }),
            Entry::Policy(_) => Ok(None),
        }
    }

    fn chosen_rows(&self, rows: &[&RawConflict]) -> Result<Option<Side>, Error> {
        self.with_views(None, |views, _| {
            if !visible(&views, rows)? {
                return Ok(None);
            }
            Ok(decision(&self.choices, rows))
        })
    }

    fn admit(
        &self,
        rows: &[&RawConflict],
        derived: Option<&worth_relational::DerivedDispute>,
    ) -> Result<(), Error> {
        self.with_views(None, |[into, from], _| {
            into.require_on_branch(Ability::Merge)?;
            Ok(into.admit_merge_choices(from, rows, derived)?)
        })
    }

    pub(super) fn with_views<T>(
        &self,
        earlier_source: Option<BranchId>,
        read: impl FnOnce([&ReadView; 2], Option<&ReadView>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let core = self.core()?;
        let binding = &self.binding;
        let (BranchMergePair { target, source }, source_head) = binding.branches()?;
        let into = core.open_view(target, binding.reader, None)?.view;
        let from = into.answer_on(source)?;
        if from.commit() != source_head || into.commit() != binding.target_head {
            return Err(MergePlanChanged.into());
        }
        let views = [&into, &from];
        let earlier = match earlier_source {
            Some(branch) => worth_query_runtime::Unknown::Branch
                .absent(into.answer_on(branch).map_err(Error::from))?,
            None => None,
        };
        let fence: &[&ReadView] = match &earlier {
            Some(view) => &[&into, &from, view],
            None => &views,
        };
        core.release_after(ReleaseFence::Views(fence), None, || {
            from.require_on_branch(Ability::Enter)?;
            if !into.allows_on_branch(Ability::Merge)? {
                into.require_on_branch(Ability::Approve)?;
            }
            read(views, earlier.as_ref())
        })
    }

    pub(super) fn with_candidate<R>(
        &self,
        f: impl FnOnce(&WorldRead<'_, P>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let core = self.core()?;
        let binding = &self.binding;
        let (BranchMergePair { target, source }, _) = binding.branches()?;
        let reader = binding.reader;
        super::super::merges::require_review(&core, reader, target, source)?;
        core.rel.with_merge_candidate(
            binding.origin.inner(),
            binding.target_head,
            reader,
            &self.choices,
            &core.review_work(),
            |preview| ReadHead::inspect_preview(&core, preview, reader, f),
        )
    }

    pub(super) fn commit(
        self,
        approval: Option<&Approval>,
        proof: Option<&crate::FreshAuthProof>,
    ) -> Result<LandingOutcome<P>, Error> {
        let core = self.core()?;
        let (pair, _) = self.binding.branches()?;
        let reader = self.binding.reader;
        core.require(pair.target, reader, Ability::Merge)?;
        let (next, reopened) = self.refresh_on(&core)?;
        let refs = core.rel.ref_transaction(pair.target, reader);
        let work = core.review_work();
        refs.check_review(next.proposal()?.inner(), &next.intent, next.heads()?, &work)?;
        let changed_plan = self.heads()? != next.heads()? || self.choices != next.choices;
        // Unknown describes what the reviewer can see. Only the landing
        // transaction can decide a withheld quorum against current grants.
        let can_attempt = next.binding.disputes.items.is_empty()
            && (next.has_landed || next.up_to_date)
            && next.readiness()?.verdict() != worth_relational::GateReadiness::Fail;
        if changed_plan || !can_attempt {
            return Ok(LandingOutcome::NotReady {
                review: wrap_merge(next),
                reopened,
            });
        }
        let plan = super::super::merges::Plan {
            resolutions: next.choices.clone(),
            reviewed_heads: Some(next.heads()?),
            expected: Some(next.proposal()?.digest()),
            approval,
        };
        match super::super::merges::land(
            refs,
            &core,
            reader,
            pair,
            (next.intent.clone(), proof),
            plan,
        ) {
            Ok(receipt) => Ok(LandingOutcome::Landed { receipt }),
            Err(ref error)
                if matches!(
                    worth_query_runtime::error_inner(error),
                    worth_query_runtime::ErrorInner::Authz(r)
                        if matches!(**r, worth_authz::Error::QuorumUnmet { .. })
                ) =>
            {
                Ok(LandingOutcome::NotReady {
                    review: wrap_merge(next),
                    reopened,
                })
            }
            Err(ref error)
                if matches!(
                    worth_query_runtime::error_inner(error),
                    worth_query_runtime::ErrorInner::Relational(r)
                        if matches!(
                            **r,
                            worth_relational::Error::MergeConflicts { .. }
                                | worth_relational::Error::MergePlanChanged
                        )
                ) =>
            {
                let (refreshed, reopened) = next.refresh_on(&core)?;
                Ok(LandingOutcome::NotReady {
                    review: wrap_merge(refreshed),
                    reopened,
                })
            }
            Err(refused) => Err(refused),
        }
    }
}

pub(in crate::session) fn merge_review<P: WorthProgram>(
    core: &Arc<Core>,
    reader: Reader,
    intent: crate::BranchIntent,
    choices: &Resolutions,
    prerequisites: Prerequisites,
    (landing, readiness): (worth_home::MergeLanding, worth_home::ApprovalReadiness),
) -> Result<MergeState<P>, Error> {
    let preview = landing.preview;
    let proposal = ApprovalProposal::new(preview.proposal);
    Ok(MergeState {
        core: Arc::downgrade(core),
        binding: Arc::new(MergeBinding {
            origin: proposal.clone(),
            reader,
            target_head: landing.target_head,
            bases: landing.bases,
            home: core.rel.home_id(),
            disputes: Disputes::issue(core, &preview.conflicts, preview.derived),
            prerequisites,
        }),
        intent,
        choices: choices.clone(),
        fast_forward: preview.fast_forward,
        up_to_date: preview.up_to_date,
        has_landed: landing.landed.is_some(),
        seal: OnceLock::from(Seal {
            proposal,
            readiness: ApprovalReadiness::new(readiness),
        }),
        signing: None,
        ticket: None,
    })
}

pub(super) fn visible(views: &[&ReadView; 2], rows: &[&RawConflict]) -> Result<bool, Error> {
    for row in rows {
        if !ReadView::merge_choice_visible(views, &row.row_key())? {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(super) fn decision(choices: &Resolutions, rows: &[&RawConflict]) -> Option<Side> {
    let side = choices.choice(&rows.first()?.row_key())?;
    rows.iter()
        .all(|row| choices.choice(&row.row_key()) == Some(side))
        .then_some(side)
}
