mod retirement;
pub(crate) use retirement::CompositeCommitRetirement;
use worth_relational::facade::history::RelationalCommitIdentity;
use worth_runtime_bridge::facade::AdmittedRuntimeWorldCorrespondenceBasis;
use worth_signal::facade::branch::SignalBranchBasisAdmissionIdentity;

use crate::basis::AdmittedCompositeRuntimeWorldBasis;
use crate::identity::{
    CompositeCommitIdentity, CompositePublicationAttemptIdentity,
    RuntimeWorldBootstrapAttemptIdentity,
};
use crate::publication::CompositeOwnerExecutionResults;

use super::{CompositeCommitAncestry, DirectedPatch, MergeParents, OrdinaryParent};

#[path = "commit/component_evidence.rs"]
mod component_evidence;
mod creation_readmission;
mod navigation;
mod readmission;
pub(crate) use readmission::ReadmittedWorldCommitDenial;

/// Explicit change posture derived from owner-issued component evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompositeComponentChangePosture {
    RetainExact,
    Published,
}

/// The parents of a composite commit: none, the one it succeeds, or the two a
/// merge joins. Variants are only materialized by the coherent commit
/// constructors below.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompositeCommitParent {
    Root,
    Ordinary(OrdinaryParent),
    Merge(MergeParents),
}

impl CompositeCommitParent {
    /// The first parent, which the moved reference selected before.
    pub fn mainline(&self) -> Option<&CompositeCommitIdentity> {
        match self {
            Self::Root => None,
            Self::Ordinary(parent) => Some(parent.commit()),
            Self::Merge(parents) => Some(parents.mainline()),
        }
    }

    /// The second parent of a merge.
    pub fn merged_source(&self) -> Option<&CompositeCommitIdentity> {
        match self {
            Self::Root | Self::Ordinary(_) => None,
            Self::Merge(parents) => Some(parents.source()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompositeCommitProvenance {
    Bootstrap(RuntimeWorldBootstrapAttemptIdentity),
    Publication(CompositePublicationAttemptIdentity),
}

/// Descriptive correlation supplied by a caller. It cannot authorize, select,
/// or identify a commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CompositeCallerCorrelation(u128);

impl CompositeCallerCorrelation {
    pub const fn new(value: u128) -> Self {
        Self(value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CompositeCommitConstructionDenial {
    OwnerMismatch,
    BasisMismatch,
    ParentMismatch,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RelationalComponentEvidence {
    RetainedExact {
        basis: worth_relational::facade::branch::RelationalBranchBasisAdmissionIdentity,
    },
    Published {
        commit: RelationalCommitIdentity,
        basis: worth_relational::facade::branch::RelationalBranchBasisAdmissionIdentity,
    },
    Forked {
        target: worth_relational::facade::branch::RelationalBranchIdentity,
        basis: worth_relational::facade::branch::RelationalBranchBasisAdmissionIdentity,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SignalComponentEvidence {
    RetainedExact {
        basis: SignalBranchBasisAdmissionIdentity,
    },
    Published(CompositeSignalPublicationIdentity),
}

/// Exact owner-issued Signal result identity carried by a changed composite
/// component. The resulting admitted basis is the only identity shared by
/// advance and fork outcomes; the operation kind remains explicit for later
/// history consumers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompositeSignalPublicationIdentity {
    Advanced(SignalBranchBasisAdmissionIdentity),
    Forked(SignalBranchBasisAdmissionIdentity),
}

impl CompositeSignalPublicationIdentity {
    fn basis_identity(&self) -> &SignalBranchBasisAdmissionIdentity {
        match self {
            Self::Advanced(identity) | Self::Forked(identity) => identity,
        }
    }
}

/// Component evidence is a coherent sum: a component is either retained at
/// the admitted basis or carries the owner-issued result of its movement.
/// There is no independent posture or correspondence field to mix in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CompositeComponentEvidence {
    relational: RelationalComponentEvidence,
    signal: SignalComponentEvidence,
}

#[derive(Debug, Clone)]
struct CompositeCommitLineage {
    ancestry: CompositeCommitAncestry,
    provenance: CompositeCommitProvenance,
}

/// One immutable composite commit. Its lineage and component
/// evidence are created as coherent variants, and correspondence is always
/// projected from the admitted basis rather than stored a second time.
#[derive(Debug)]
pub struct CompositeRuntimeWorldCommit {
    identity: CompositeCommitIdentity,
    basis: Option<AdmittedCompositeRuntimeWorldBasis>,
    lineage: CompositeCommitLineage,
    component_evidence: CompositeComponentEvidence,
    caller_correlation: Option<CompositeCallerCorrelation>,
    navigated: bool,
    _memory: Option<worth_execution::ExecutionMemoryReservation>,
}

impl CompositeRuntimeWorldCommit {
    pub(crate) fn from_root_bootstrap(
        identity: CompositeCommitIdentity,
        basis: AdmittedCompositeRuntimeWorldBasis,
        bootstrap: RuntimeWorldBootstrapAttemptIdentity,
        caller_correlation: Option<CompositeCallerCorrelation>,
    ) -> Result<Self, CompositeCommitConstructionDenial> {
        require_owner(identity.owner_identity(), basis.owner_identity())?;
        require_owner(identity.owner_identity(), bootstrap.owner_identity())?;
        let component_evidence = CompositeComponentEvidence::retained(&basis);
        Ok(Self {
            identity,
            basis: Some(basis),
            lineage: CompositeCommitLineage {
                ancestry: CompositeCommitAncestry::root(),
                provenance: CompositeCommitProvenance::Bootstrap(bootstrap),
            },
            component_evidence,
            caller_correlation,
            navigated: false,
            _memory: None,
        })
    }

    #[cfg(test)]
    pub(crate) fn from_ordinary_publication(
        identity: CompositeCommitIdentity,
        predecessor: &CompositeRuntimeWorldCommit,
        basis: AdmittedCompositeRuntimeWorldBasis,
        publication: CompositePublicationAttemptIdentity,
        owner_results: &CompositeOwnerExecutionResults,
        caller_correlation: Option<CompositeCallerCorrelation>,
    ) -> Result<Self, CompositeCommitConstructionDenial> {
        let ancestry = predecessor.ordinary_successor();
        Self::from_publication(
            identity,
            ancestry,
            predecessor,
            basis,
            publication,
            owner_results,
            caller_correlation,
        )
    }

    /// The commit one publication records, with the ancestry its history
    /// reserved. A merge succeeds its mainline's components.
    pub(crate) fn from_publication(
        identity: CompositeCommitIdentity,
        ancestry: CompositeCommitAncestry,
        predecessor: &CompositeRuntimeWorldCommit,
        basis: AdmittedCompositeRuntimeWorldBasis,
        publication: CompositePublicationAttemptIdentity,
        owner_results: &CompositeOwnerExecutionResults,
        caller_correlation: Option<CompositeCallerCorrelation>,
    ) -> Result<Self, CompositeCommitConstructionDenial> {
        Self::from_components(
            identity,
            ancestry,
            predecessor,
            basis,
            publication,
            caller_correlation,
            None,
            |before, after| {
                CompositeComponentEvidence::from_owner_results(owner_results, before, after)
            },
        )
    }

    fn from_components(
        identity: CompositeCommitIdentity,
        ancestry: CompositeCommitAncestry,
        predecessor: &CompositeRuntimeWorldCommit,
        basis: AdmittedCompositeRuntimeWorldBasis,
        publication: CompositePublicationAttemptIdentity,
        caller_correlation: Option<CompositeCallerCorrelation>,
        memory: Option<worth_execution::ExecutionMemoryReservation>,
        components: impl FnOnce(
            &AdmittedCompositeRuntimeWorldBasis,
            &AdmittedCompositeRuntimeWorldBasis,
        )
            -> Result<CompositeComponentEvidence, CompositeCommitConstructionDenial>,
    ) -> Result<Self, CompositeCommitConstructionDenial> {
        require_owner(identity.owner_identity(), basis.owner_identity())?;
        require_owner(
            identity.owner_identity(),
            predecessor.identity().owner_identity(),
        )?;
        require_owner(identity.owner_identity(), publication.owner_identity())?;
        require_owner(
            identity.owner_identity(),
            predecessor.basis().owner_identity(),
        )?;
        if ancestry.parent().mainline() != Some(predecessor.identity()) {
            return Err(CompositeCommitConstructionDenial::ParentMismatch);
        }
        let component_evidence = components(predecessor.basis(), &basis)?;
        Ok(Self {
            identity,
            basis: Some(basis),
            lineage: CompositeCommitLineage {
                ancestry,
                provenance: CompositeCommitProvenance::Publication(publication),
            },
            component_evidence,
            caller_correlation,
            navigated: false,
            _memory: memory,
        })
    }

    fn from_horizon(
        identity: CompositeCommitIdentity,
        ancestry: CompositeCommitAncestry,
        basis: AdmittedCompositeRuntimeWorldBasis,
        publication: CompositePublicationAttemptIdentity,
        memory: Option<worth_execution::ExecutionMemoryReservation>,
        component_evidence: CompositeComponentEvidence,
    ) -> Result<Self, CompositeCommitConstructionDenial> {
        require_owner(identity.owner_identity(), basis.owner_identity())?;
        for parent in [
            ancestry.parent().mainline(),
            ancestry.parent().merged_source(),
        ]
        .into_iter()
        .flatten()
        {
            require_owner(identity.owner_identity(), parent.owner_identity())?;
        }
        require_owner(identity.owner_identity(), publication.owner_identity())?;
        Ok(Self {
            identity,
            basis: Some(basis),
            lineage: CompositeCommitLineage {
                ancestry,
                provenance: CompositeCommitProvenance::Publication(publication),
            },
            component_evidence,
            caller_correlation: None,
            navigated: false,
            _memory: memory,
        })
    }

    pub fn identity(&self) -> &CompositeCommitIdentity {
        &self.identity
    }

    pub fn parent(&self) -> &CompositeCommitParent {
        self.lineage.ancestry.parent()
    }

    /// The topological generation: 0 for a root, otherwise one more than the
    /// newest parent's. Recorded with the commit and never recomputed.
    pub fn generation(&self) -> u64 {
        self.lineage.ancestry.generation()
    }

    pub(crate) fn ancestry(&self) -> &CompositeCommitAncestry {
        &self.lineage.ancestry
    }

    #[cfg(test)]
    pub(crate) fn ordinary_successor(&self) -> CompositeCommitAncestry {
        CompositeCommitAncestry::ordinary(self.identity.clone(), self.generation())
            .expect("a test commit has a next generation")
    }

    /// Which edge of history this commit picked or reverted, if it did.
    pub(crate) fn patch(&self) -> Option<&DirectedPatch> {
        self.lineage.ancestry.patch()
    }

    /// Whether this commit's change is events of its own. A merge and a pick
    /// carry other commits' events, and creating a branch changes nothing.
    pub(crate) fn authors_events(&self) -> bool {
        match self.patch() {
            Some(patch) => patch.direction.authors(),
            None => {
                self.parent().merged_source().is_none() && !self.component_evidence.creates_branch()
            }
        }
    }

    pub fn basis(&self) -> &AdmittedCompositeRuntimeWorldBasis {
        self.basis
            .as_ref()
            .expect("only serving commit exposes original basis")
    }

    pub fn relational_change(&self) -> CompositeComponentChangePosture {
        self.component_evidence.relational_posture()
    }

    pub fn signal_change(&self) -> CompositeComponentChangePosture {
        self.component_evidence.signal_posture()
    }

    /// Correspondence is derived from the one admitted composite basis. No
    /// independently supplied or stored correspondence authority exists.
    pub fn correspondence_basis(&self) -> &AdmittedRuntimeWorldCorrespondenceBasis {
        self.basis().correspondence_basis()
    }

    pub fn provenance(&self) -> &CompositeCommitProvenance {
        &self.lineage.provenance
    }

    pub fn caller_correlation(&self) -> Option<CompositeCallerCorrelation> {
        self.caller_correlation
    }

    pub fn relational_publication_identity(&self) -> Option<&RelationalCommitIdentity> {
        self.component_evidence.relational_publication_identity()
    }

    pub fn relational_fork_target_identity(
        &self,
    ) -> Option<&worth_relational::facade::branch::RelationalBranchIdentity> {
        self.component_evidence.relational_fork_target_identity()
    }

    pub fn signal_publication_identity(&self) -> Option<&CompositeSignalPublicationIdentity> {
        self.component_evidence.signal_publication_identity()
    }

    pub(crate) fn matches_owner_results(
        &self,
        predecessor: &AdmittedCompositeRuntimeWorldBasis,
        results: &CompositeOwnerExecutionResults,
    ) -> bool {
        self.component_evidence
            .matches_owner_results(results, predecessor, self.basis())
    }
}

fn require_owner(
    expected: crate::identity::RuntimeWorldOwnerIdentity,
    actual: crate::identity::RuntimeWorldOwnerIdentity,
) -> Result<(), CompositeCommitConstructionDenial> {
    if expected == actual {
        Ok(())
    } else {
        Err(CompositeCommitConstructionDenial::OwnerMismatch)
    }
}
