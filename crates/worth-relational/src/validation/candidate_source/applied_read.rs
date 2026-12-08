//! A compiled Source loan over one real, unpublished coupled assembly prefix.
use super::applied_affinity::AppliedSourceAffinity;
use worth_relational_mutation::internal_port::mvcc::validation::proposal_identity::RelationalMutationProposalIdentityOwnerPort as _;
use worth_relational_mutation::internal_port::validation::candidate_source::preparation::rows::ManagedIndexSourceRowsOwnerPort as _;
mod publication;
use super::{
    ManagedIndexSourcePreparationDenial as Denial, ManagedIndexSourceProgram,
    ManagedIndexSourceRows, NativeManagedSourceInterpretation,
};
use crate::derived_relation::definition::DerivedRelationDenial as Definition;
use crate::derived_relation::read_denial::DerivedRelationReadDenial;
use crate::identity::data::EntityId;
use crate::mvcc::publication::companion::preflight_stop::CompanionPreflightStop;
use crate::mvcc::validation::proposal_identity::RelationalMutationProposalIdentity;
use crate::runtime::{RelationalAppliedCandidateReadIdentity, RelationalPinnedRead};
use crate::visibility::materialization::read_records::projection::view::VisibilityProjectionView;
pub use publication::ManagedIndexAppliedSourcePublication;
use std::sync::Arc;
use worth_execution::ExecutionRequest;

/// Physical Source custody for an exact applied image. It grants neither
/// principal READ admission nor a positioned Source/currentness/settlement.
/// Only the coupled assembly owner can issue it; every row operation borrows
/// the caller's original request and the compiled Source projection machinery.
pub struct ManagedIndexAppliedSourceRead<'candidate> {
    _owner: &'candidate RelationalMutationProposalIdentity,
    assembly: Option<&'candidate crate::mvcc::RelationalAuthoredCoupledCandidate<'candidate>>,
    pub(crate) projection: VisibilityProjectionView,
    pin: RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
    pub(super) affinity: Arc<AppliedSourceAffinity>,
    interpretation: Arc<NativeManagedSourceInterpretation>,
}

impl<'candidate> ManagedIndexAppliedSourceRead<'candidate> {
    pub(crate) fn issue(
        execution: &ExecutionRequest<'_, '_>,
        owner: &'candidate RelationalMutationProposalIdentity,
        pin: RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
        program: &ManagedIndexSourceProgram,
        scope: EntityId,
    ) -> Result<Self, Denial> {
        execution
            .check_live()
            .map_err(|cause| DerivedRelationReadDenial::Request(cause.into()))?;
        if !owner.same_proposal_sequence(pin.candidate_identity().proposal()) {
            return Err(Denial::ForeignSource);
        }
        let interpretation = pin
            .candidate_identity()
            .proposal()
            .source_interpretation()
            .ok_or(Denial::ForeignSource)?;
        let generation = interpretation.current_registration_generation()?;
        let projection = pin.project_candidate();
        let metadata = execution
            .reserve_retained_memory(size_of::<AppliedSourceAffinity>() as u64)
            .map_err(|cause| DerivedRelationReadDenial::Request(cause.into()))?;
        let source = Self {
            _owner: owner,
            assembly: None,
            projection,
            affinity: Arc::new(AppliedSourceAffinity {
                proposal: pin.candidate_identity().proposal().clone(),
                program: program.clone(),
                scope,
                generation,
                _memory: metadata,
            }),
            interpretation,
            pin,
        };
        // Missing/foreign scope is a refusal, never an empty Source.
        if source.rows(*execution)?.entity_kind(scope)? != program.scope_kind() {
            return Err(Definition::InvalidMemberDomain.into());
        }
        Ok(source)
    }

    pub(crate) fn with_assembly(
        mut self,
        assembly: &'candidate crate::mvcc::RelationalAuthoredCoupledCandidate<'candidate>,
    ) -> Self {
        self.assembly = Some(assembly);
        self
    }

    /// Borrow the maintained work of this exact prefix. A historical prefix
    /// can still supply its own rows, but cannot use the live delta.
    pub fn prepare_maintained_root(
        &self,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<
        Option<(
            Arc<dyn std::any::Any + Send + Sync>,
            super::ManagedIndexSourceChanges,
        )>,
        Denial,
    > {
        match self.assembly {
            Some(assembly) => assembly.prepare_managed_read_root(execution, self),
            None => Ok(None),
        }
    }

    pub(crate) fn read_interpretation(
        &self,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<Option<Arc<NativeManagedSourceInterpretation>>, Denial> {
        use worth_relational_branch::internal_port::branch::root_snapshot_custody::VisibilityProjectionViewOwnerPort as _;
        let root = self
            .projection
            .selected_root()
            .ok_or(Denial::ForeignSource)?;
        self.interpretation
            .for_applied_read(execution, root)
            .map_err(Denial::Content)
    }

    /// Retain the real loan's publication affinity. This is still unpublished
    /// Source custody; only observation of its actual commit can position it.
    pub fn publication_support(&self) -> ManagedIndexAppliedSourcePublication {
        ManagedIndexAppliedSourcePublication::new(Arc::clone(&self.affinity))
    }

    pub fn candidate_identity(&self) -> &RelationalAppliedCandidateReadIdentity {
        self.pin.candidate_identity()
    }
    /// The exact image already borrowed by this Source loan, without any
    /// committed position or completed Query read authority.
    pub fn candidate_pin(&self) -> &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity> {
        &self.pin
    }
    pub fn program(&self) -> &ManagedIndexSourceProgram {
        &self.affinity.program
    }
    pub fn scope(&self) -> EntityId {
        self.affinity.scope
    }
    pub fn rows<'a>(
        &'a self,
        execution: ExecutionRequest<'a, 'a>,
    ) -> Result<ManagedIndexSourceRows<'a>, Denial> {
        if self.interpretation.current_registration_generation()? != self.affinity.generation {
            return Err(Denial::Publication(
                CompanionPreflightStop::RegistrationChanged,
            ));
        }
        execution
            .check_live()
            .map_err(|cause| DerivedRelationReadDenial::Request(cause.into()))?;
        Ok(super::projection::applied_rows(
            &self.projection,
            &self.affinity,
            execution,
        ))
    }
}
