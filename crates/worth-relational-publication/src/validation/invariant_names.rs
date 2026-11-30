//! The persistent names installed invariants read while one proposal is
//! validated.
//!
//! Committed reads answer from the branch's derived name index at the
//! proposal's basis commit. Proposed reads overlay the commit's own names,
//! previewed once, on first need, by the commit's naming authority
//! ([`preview_commit_names`]), only while the branch's naming basis is still
//! the proposal's basis. A refused or stale preview is kept: the owner
//! refuses the commit with that exact naming denial, or with a retryable
//! stale-basis conflict ([`ProposalNameSource::settle`]).

use std::sync::{Mutex, OnceLock};
#[path = "invariant_names/view.rs"]
mod view;
use view::ProposalNames;
#[path = "invariant_names/group_preview.rs"]
mod group_preview;

use worth_relational_contracts::internal_port as contracts;
use worth_relational_lineage::internal_port as lineage;
use worth_relational_mutation::internal_port::validation::custom_rule::{
    CustomInvariantNamePosture as Posture, CustomInvariantNameReadDenial as Denial,
    CustomInvariantNameSource, CustomInvariantNameView, CustomInvariantReadBudget,
    CustomInvariantRecordName as RecordName,
};

use contracts::history::data::commit_receipt::RelationalCommitReceipt;
use contracts::history::data::coordinates::{BranchId, CommitId};
use contracts::history::data::receipt_parents::ReceiptParents;
use contracts::lineage::data::{LineageNameDenial, PersistentNameSubjectKind};
use contracts::schema::data::RelationalSchemaRegistry;
use contracts::transactions::data::outcomes::transaction_commit_error::{
    TransactionCommitError, TransactionCommitErrorOwnerPort as _,
};
use lineage::lineage::access::name_observation_view::{
    PersistentNameObservationView, PersistentNameObservationViewOwnerPort as ViewPort,
};
use lineage::lineage::authority::{
    preview_commit_names, CommitNamePreviewInput, PendingCommitNames, PendingRecordName,
};
use lineage::lineage::index::PersistentNameIndexDenial;
use lineage::lineage::tiered::NamingReadScope;
use lineage::runtime::state::subsystems::lineage::naming_basis_binding::LineageNamingBasisBinding;
use lineage::runtime::state::subsystems::lineage::NamingBasisUnavailable;
use worth_relational_mutation::internal_port::aggregate_identity::proposal::AggregateInvocation;
use worth_relational_mutation::internal_port::mvcc::validation::proposal_identity::RelationalMutationProposalIdentityOwnerPort as _;

/// One proposal's persistent names for its installed invariants.
pub struct ProposalNameSource<'a> {
    naming: &'a LineageNamingBasisBinding,
    schema: &'a RelationalSchemaRegistry,
    proposal: ProposalNameInputs<'a>,
    pending: OnceLock<NamePreview>,
    preparing: Mutex<()>,
}

/// What one proposal's name preview settled to.
#[derive(Debug)]
pub enum NamePreview {
    Names(PendingCommitNames),
    Refused(LineageNameDenial),
    Unavailable {
        commit: RelationalCommitReceipt,
        reason: NamingBasisUnavailable,
    },
    /// The branch's naming basis holds a later commit's lineage than the
    /// proposal's basis: a preview there would read another commit's names,
    /// so it never runs.
    Stale {
        basis: Option<CommitId>,
        latest: CommitId,
    },
}

/// A settled preview, carried into a later step of the same proposal whose
/// applied state is unchanged, so its names are not minted twice.
#[derive(Debug, Default)]
pub struct ProposalNameCarry(Option<NamePreview>);

impl ProposalNameCarry {
    /// This carry when `unchanged`; otherwise nothing.
    pub fn kept_while(self, unchanged: bool) -> Self {
        if unchanged {
            self
        } else {
            Self(None)
        }
    }
}

/// The applied proposal, its branch and basis commit.
pub struct ProposalNameInputs<'a> {
    pub branch: BranchId,
    pub commit: CommitId,
    /// `None` for an empty branch, which has no committed names.
    pub basis: Option<CommitId>,
    pub staged: &'a worth_relational_storage::internal_port::storage::overlay::working_state::WorkingState,
    pub version_id: contracts::identity::data::primitives::VersionId,
    pub outcome: &'a worth_relational_mutation::internal_port::authority::mutation::execution::MutationApplyOutcome,
    pub naming_plan: Option<&'a contracts::lineage::data::CommitNamingPlan>,
    pub aggregate: Option<AggregateInvocation<'a>>,
}

impl ProposalNameInputs<'_> {
    fn receipt(&self) -> RelationalCommitReceipt {
        RelationalCommitReceipt {
            commit_id: self.commit,
            version_id: self.version_id,
            branch_id: self.branch.clone(),
            parents: ReceiptParents::from(self.basis),
        }
    }
}

impl<'a> ProposalNameSource<'a> {
    pub fn new(
        naming: &'a LineageNamingBasisBinding,
        schema: &'a RelationalSchemaRegistry,
        proposal: ProposalNameInputs<'a>,
        carry: ProposalNameCarry,
    ) -> Self {
        let pending = OnceLock::new();
        if let Some(preview) = carry.0 {
            let _ = pending.set(preview);
        }
        Self {
            naming,
            schema,
            proposal,
            pending,
            preparing: Mutex::new(()),
        }
    }

    /// Settles a validation step that read these names (`settle_step`) and
    /// returns the preview to carry into the proposal's next step.
    pub fn settle<T>(
        self,
        step: Result<T, TransactionCommitError>,
    ) -> (Result<T, TransactionCommitError>, ProposalNameCarry) {
        let preview = self.pending.into_inner();
        (
            settle_step(preview.as_ref(), step),
            ProposalNameCarry(preview),
        )
    }

    fn pending(&self, scope: &NamingReadScope<'_>) -> Result<&PendingCommitNames, Denial> {
        // A rule's stop belongs to that payer. Cache only the owner's result
        // once its admitted preparation completed.
        if self.pending.get().is_none() {
            let _preparing = self
                .preparing
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if self.pending.get().is_none() {
                let _ = self.pending.set(self.prepare_names(scope)?);
            }
        }
        match self.pending.get().ok_or(Denial::Unavailable)? {
            NamePreview::Names(names) => Ok(names),
            NamePreview::Refused(denial) => Err(Denial::Naming(denial.clone())),
            NamePreview::Unavailable { reason, .. } => Err(naming_unavailable(*reason)),
            NamePreview::Stale { .. } => Err(Denial::StaleBasis),
        }
    }

    fn prepare_names(&self, scope: &NamingReadScope<'_>) -> Result<NamePreview, Denial> {
        let basis = self.naming.read_guard(self.proposal.branch.clone());
        if let Some(latest) = basis.latest_basis_commit()
            && !naming_basis_current(Some(latest), self.proposal.basis)
        {
            let basis = self.proposal.basis;
            return Ok(NamePreview::Stale { basis, latest });
        }
        let outcome = self.proposal.outcome;
        let width = outcome.effect.publication.changed_records.len() as u64;
        scope
            .checkpoint(width, width.saturating_mul(1024))
            .map_err(Denial::Access)?;
        let preview = preview_commit_names(CommitNamePreviewInput {
            staged: self.proposal.staged,
            version_id: self.proposal.version_id,
            changed_records: &outcome.effect.publication.changed_records,
            created_entities: &outcome.created_entities,
            created_relations: &outcome.created_relations,
            naming_plan: self.proposal.naming_plan,
            scheme_registry: self.schema.persistent_name_schemes(),
            schema_registry: Some(self.schema),
            basis: &basis.read_in(scope),
            graph_selection: None,
        });
        if let Some(denial) = scope.access_denial() {
            return Err(Denial::Access(denial));
        }
        if let Err(denial) = scope
            .settle()
            .map_err(NamingBasisUnavailable::Storage)
            .and_then(|()| basis.settle())
        {
            return Ok(NamePreview::Unavailable {
                commit: self.proposal.receipt(),
                reason: denial,
            });
        }
        Ok(preview.map_or_else(NamePreview::Refused, NamePreview::Names))
    }
}

fn naming_unavailable(denial: NamingBasisUnavailable) -> Denial {
    match denial {
        NamingBasisUnavailable::Storage(cause) => Denial::IndexStorageUnavailable(cause),
        NamingBasisUnavailable::Unrecoverable => Denial::IndexUnavailable,
    }
}

/// Whether a branch naming basis whose latest lineage commit is `latest`
/// is still the basis of a proposal at `basis`: nothing after it.
pub fn naming_basis_current(latest: Option<CommitId>, basis: Option<CommitId>) -> bool {
    latest.is_none_or(|latest| basis.is_some_and(|basis| latest <= basis))
}

/// A step that read the proposal's names, settled against what its preview
/// met. A cancellation or execution stop stays the step's own. Otherwise a
/// refused naming plan refuses with its exact naming denial, and a stale
/// basis with a retryable stale-basis conflict, ahead of any verdict that
/// read rests on.
pub fn settle_step<T>(
    preview: Option<&NamePreview>,
    step: Result<T, TransactionCommitError>,
) -> Result<T, TransactionCommitError> {
    use contracts::transactions::data::outcomes::commit_conflict::CommitConflictOwnerPort as _;
    use contracts::transactions::data::outcomes::{commit_conflict, conflict_class};
    if matches!(
        step,
        Err(TransactionCommitError::Interrupted { .. } | TransactionCommitError::Execution { .. })
    ) {
        return step;
    }
    match preview {
        Some(NamePreview::Refused(denial)) => {
            Err(TransactionCommitError::lineage_name_denial(denial.clone()))
        }
        Some(NamePreview::Unavailable { commit, reason }) => Err(
            crate::authority::commit::lineage_preparation::naming_basis_commit_error(
                commit, *reason,
            ),
        ),
        Some(NamePreview::Stale { basis, latest }) => Err(TransactionCommitError::conflict(
            commit_conflict::CommitConflict::new(
                conflict_class::ConflictClass::StaleValidationBasis {
                    detail: format!(
                        "branch names advanced to commit {latest:?} past proposal basis {basis:?}"
                    ),
                },
            ),
        )),
        Some(NamePreview::Names(_)) | None => step,
    }
}

impl CustomInvariantNameSource for ProposalNameSource<'_> {
    fn read_with_budget(
        &self,
        posture: Posture,
        budget: Option<&CustomInvariantReadBudget<'_>>,
        read: &mut dyn FnMut(&dyn CustomInvariantNameView),
    ) -> Result<(), Denial> {
        let admit = |work, bytes| {
            let Some(budget) = budget else { return Ok(()) };
            budget.checkpoint(work).and_then(|()| budget.claim_retained(bytes)).map_err(|cause| {
                contracts::validation::data::custom_rule::access_denial::CustomInvariantAccessDenial::from_native_read(cause, "persistent names")
            })
        };
        let scope = if budget.is_some() {
            NamingReadScope::admitted(&admit)
        } else {
            NamingReadScope::new()
        };
        let pending = match posture {
            Posture::Committed => None,
            Posture::Proposed => Some(self.pending(&scope)?),
        };
        // The preview's own guard is released before this one is taken.
        let guard = self.naming.read_guard(self.proposal.branch.clone());
        let index = guard
            .name_index()
            .map_err(|denial| naming_unavailable(denial.into()))?;
        let committed = self.proposal.basis.map(|basis| {
            <PersistentNameObservationView<'_> as ViewPort<'_>>::new(index, &scope, basis)
        });
        let groups = std::cell::OnceCell::new();
        let group_preview = || {
            groups
                .get_or_init(|| {
                    pending
                        .map(|pending| {
                            self.proposal
                                .group_preview(&guard, &scope, committed, pending, budget, &admit)
                        })
                        .transpose()
                })
                .as_ref()
                .map(Option::as_ref)
                .map_err(Clone::clone)
        };
        read(&ProposalNames {
            committed,
            pending,
            commit: self.proposal.commit,
            group_preview: &group_preview,
        });
        if let Some(denial) = scope.access_denial() {
            return Err(Denial::Access(denial));
        }
        scope.settle_index().map_err(|denial| match denial {
            PersistentNameIndexDenial::BasisPruned {
                basis,
                retention_floor,
            } => Denial::BasisPruned {
                basis,
                retention_floor,
            },
            _ => naming_unavailable((&denial).into()),
        })?;
        if let Some(Err(denial)) = groups.into_inner() {
            return Err(denial);
        }
        guard.settle().map_err(naming_unavailable)?;
        Ok(())
    }

    fn scheme_subject(&self, scheme_id: &str) -> Option<(PersistentNameSubjectKind, String)> {
        let scheme = self.schema.persistent_name_scheme(scheme_id)?;
        Some((scheme.subject_kind(), scheme.subject_name().to_owned()))
    }

    fn group_scheme(&self, group: &str) -> Option<String> {
        self.schema
            .persistent_name_scheme_id(PersistentNameSubjectKind::Group, group)
    }
}

impl crate::authority::commit::phases::applied_mutation::AppliedDraftCustody {
    /// This applied proposal's persistent names as its installed invariants
    /// read them, over the same naming basis and schema finalization uses.
    pub fn proposal_names<'a>(
        &'a self,
        lineage: crate::authority::commit::lineage_preparation::LineagePreparationAuthority<'a>,
        input: &'a impl crate::authority::commit::pipeline::publication_validation::DraftValidationInput,
        naming_plan: Option<&'a contracts::lineage::data::CommitNamingPlan>,
        identity: &worth_relational_mutation::internal_port::mvcc::validation::proposal_identity::RelationalMutationProposalIdentity,
        aggregate: Option<AggregateInvocation<'a>>,
        carry: ProposalNameCarry,
    ) -> ProposalNameSource<'a> {
        let proposal = ProposalNameInputs {
            branch: input.target_branch().clone(),
            commit: identity.commit_id(),
            basis: input.basis().observation().commit_id(),
            staged: self.state(),
            version_id: identity.proposed_version_id(),
            outcome: &self.outcome,
            naming_plan,
            aggregate,
        };
        ProposalNameSource::new(lineage.naming, lineage.schema, proposal, carry)
    }
}

#[path = "invariant_names/candidate.rs"]
mod candidate;

#[cfg(test)]
#[path = "invariant_names_tests.rs"]
mod tests;
