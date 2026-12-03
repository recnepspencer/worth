//! Recovered commits use the actual acting owners, never live execution results.
use super::*;
use crate::history::RecoveredWorldOwnerEvidenceRef;
use std::{alloc::Layout, sync::Arc};
use worth_execution::{ExecutionRequest, WorkCeilingDenial};
use worth_relational::facade::durability::RelationalRecordedSuccessorRefusal;

#[derive(Debug)]
pub(crate) enum ReadmittedWorldCommitDenial {
    Request(WorkCeilingDenial),
    CapacityOverflow,
    Native(RelationalRecordedSuccessorRefusal),
    Construction(CompositeCommitConstructionDenial),
}
impl CompositeRuntimeWorldCommit {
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
        // An opaque horizon may have folded an earlier settlement.
        let output_history_cutoff = Some(native_commit(&basis));
        Ok(Self {
            identity,
            basis: Some(basis),
            lineage: CompositeCommitLineage {
                ancestry,
                provenance: CompositeCommitProvenance::Publication(publication),
                output_history_cutoff,
            },
            component_evidence,
            caller_correlation: None,
            navigated: false,
            _memory: memory,
        })
    }

    pub(crate) fn from_readmitted_publication(
        request: &ExecutionRequest<'_, '_>,
        identity: CompositeCommitIdentity,
        ancestry: CompositeCommitAncestry,
        predecessor: &CompositeRuntimeWorldCommit,
        basis: AdmittedCompositeRuntimeWorldBasis,
        publication: CompositePublicationAttemptIdentity,
        owners: RecoveredWorldOwnerEvidenceRef<'_>,
    ) -> Result<Arc<Self>, ReadmittedWorldCommitDenial> {
        use ReadmittedWorldCommitDenial as Denial;
        request.consult().map_err(Denial::Request)?;
        let layout = Layout::new::<[std::sync::atomic::AtomicUsize; 2]>()
            .extend(Layout::new::<Self>())
            .map_err(|_| Denial::CapacityOverflow)?
            .0
            .pad_to_align();
        let native_bytes = owners.relational().map_or(0, |native| {
            native.effect().subject().receipt().branch_id.0.len()
        });
        let bytes = layout
            .size()
            .checked_add(native_bytes)
            .and_then(|bytes| u64::try_from(bytes).ok())
            .ok_or(Denial::CapacityOverflow)?;
        let memory = request
            .reserve_retained_memory(bytes)
            .map_err(Denial::Request)?;
        let mismatch = || Denial::Construction(CompositeCommitConstructionDenial::BasisMismatch);
        let before = predecessor.basis();
        let relational = match owners.relational() {
            Some(native) => {
                if native.predecessor().admission_identity()
                    != before.relational_basis().admission_identity()
                    || native.successor().admission_identity()
                        != basis.relational_basis().admission_identity()
                {
                    return Err(mismatch());
                }
                RelationalComponentEvidence::Published {
                    commit: native
                        .readmitted_commit_identity()
                        .map_err(Denial::Native)?,
                    basis: basis.relational_basis().admission_identity().clone(),
                }
            }
            None => {
                if before.relational_basis().admission_identity()
                    != basis.relational_basis().admission_identity()
                {
                    return Err(mismatch());
                }
                RelationalComponentEvidence::RetainedExact {
                    basis: basis.relational_basis().admission_identity().clone(),
                }
            }
        };
        let signal = match owners.signal() {
            Some(signal) => {
                if signal.basis().admission_identity() != basis.signal_basis().admission_identity()
                    || signal.basis().observation().branch_id()
                        != before.signal_basis().observation().branch_id()
                    // Signal has already verified consecutive issuance in its
                    // own journal. The selected predecessor can be older
                    // than that journal's tip after workspace navigation.
                    || signal.basis().observation().generation()
                        <= before.signal_basis().observation().generation()
                {
                    return Err(mismatch());
                }
                use worth_signal::facade::durability::SignalAuthoredBranchChange;
                let identity = match signal.original().change() {
                    SignalAuthoredBranchChange::Advanced => {
                        CompositeSignalPublicationIdentity::Advanced(
                            signal.basis().admission_identity().clone(),
                        )
                    }
                    SignalAuthoredBranchChange::Created { .. }
                    | SignalAuthoredBranchChange::SnapshotCaptured
                    | SignalAuthoredBranchChange::Restored
                    | SignalAuthoredBranchChange::Retired => return Err(mismatch()),
                };
                SignalComponentEvidence::Published(identity)
            }
            None => {
                if before.signal_basis().admission_identity()
                    != basis.signal_basis().admission_identity()
                    || before.correspondence_basis().admission_identity()
                        != basis.correspondence_basis().admission_identity()
                {
                    return Err(mismatch());
                }
                SignalComponentEvidence::RetainedExact {
                    basis: basis.signal_basis().admission_identity().clone(),
                }
            }
        };
        let result = Self::from_components(
            identity,
            ancestry,
            predecessor,
            basis,
            publication,
            None,
            memory,
            |_, _| Ok(CompositeComponentEvidence { relational, signal }),
        )
        .map_err(Denial::Construction)?;
        Ok(Arc::new(result))
    }

    pub(crate) fn from_readmitted_horizon_publication(
        request: &ExecutionRequest<'_, '_>,
        identity: CompositeCommitIdentity,
        ancestry: CompositeCommitAncestry,
        basis: AdmittedCompositeRuntimeWorldBasis,
        publication: CompositePublicationAttemptIdentity,
        native_commit: Option<RelationalCommitIdentity>,
        signal: Option<&worth_signal::facade::durability::SignalReadmittedSourcePoint>,
    ) -> Result<Arc<Self>, ReadmittedWorldCommitDenial> {
        use ReadmittedWorldCommitDenial as Denial;
        request.consult().map_err(Denial::Request)?;
        let mismatch = || Denial::Construction(CompositeCommitConstructionDenial::BasisMismatch);
        let relational = match native_commit {
            Some(commit) => RelationalComponentEvidence::Published {
                commit,
                basis: basis.relational_basis().admission_identity().clone(),
            },
            None => RelationalComponentEvidence::RetainedExact {
                basis: basis.relational_basis().admission_identity().clone(),
            },
        };
        let signal = match signal {
            Some(actual) => {
                if actual.basis().admission_identity() != basis.signal_basis().admission_identity()
                {
                    return Err(mismatch());
                }
                use worth_signal::facade::durability::SignalAuthoredBranchChange;
                match actual.original().change() {
                    SignalAuthoredBranchChange::Advanced => SignalComponentEvidence::Published(
                        CompositeSignalPublicationIdentity::Advanced(
                            actual.basis().admission_identity().clone(),
                        ),
                    ),
                    SignalAuthoredBranchChange::Created { .. }
                    | SignalAuthoredBranchChange::SnapshotCaptured
                    | SignalAuthoredBranchChange::Restored
                    | SignalAuthoredBranchChange::Retired => return Err(mismatch()),
                }
            }
            None => SignalComponentEvidence::RetainedExact {
                basis: basis.signal_basis().admission_identity().clone(),
            },
        };
        let memory = reserve_horizon_commit_memory(request, 0)?;
        let result = Self::from_horizon(
            identity,
            ancestry,
            basis,
            publication,
            memory,
            CompositeComponentEvidence { relational, signal },
        )
        .map_err(Denial::Construction)?;
        Ok(Arc::new(result))
    }

    pub(crate) fn from_readmitted_horizon_branch_creation(
        request: &ExecutionRequest<'_, '_>,
        identity: CompositeCommitIdentity,
        ancestry: CompositeCommitAncestry,
        basis: AdmittedCompositeRuntimeWorldBasis,
        attempt: CompositePublicationAttemptIdentity,
        native_forked: bool,
        signal: Option<&worth_signal::facade::durability::SignalReadmittedSourcePoint>,
    ) -> Result<Arc<Self>, ReadmittedWorldCommitDenial> {
        use ReadmittedWorldCommitDenial as Denial;
        request.consult().map_err(Denial::Request)?;
        let mismatch = || Denial::Construction(CompositeCommitConstructionDenial::BasisMismatch);
        if !native_forked && signal.is_none() {
            return Err(mismatch());
        }
        let relational = if native_forked {
            RelationalComponentEvidence::Forked {
                target: basis.relational_basis().identity().clone(),
                basis: basis.relational_basis().admission_identity().clone(),
            }
        } else {
            RelationalComponentEvidence::RetainedExact {
                basis: basis.relational_basis().admission_identity().clone(),
            }
        };
        let signal = match signal {
            Some(actual) => {
                if actual.basis().admission_identity() != basis.signal_basis().admission_identity()
                {
                    return Err(mismatch());
                }
                use worth_signal::facade::durability::SignalAuthoredBranchChange;
                match actual.original().change() {
                    SignalAuthoredBranchChange::Created {
                        parent: Some(_), ..
                    } => SignalComponentEvidence::Published(
                        CompositeSignalPublicationIdentity::Forked(
                            basis.signal_basis().admission_identity().clone(),
                        ),
                    ),
                    SignalAuthoredBranchChange::Created { parent: None, .. }
                    | SignalAuthoredBranchChange::Advanced
                    | SignalAuthoredBranchChange::SnapshotCaptured
                    | SignalAuthoredBranchChange::Restored
                    | SignalAuthoredBranchChange::Retired => return Err(mismatch()),
                }
            }
            None => SignalComponentEvidence::RetainedExact {
                basis: basis.signal_basis().admission_identity().clone(),
            },
        };
        let extra = if native_forked {
            basis.relational_basis().descriptor().branch_id().0.len()
        } else {
            0
        };
        let memory = reserve_horizon_commit_memory(request, extra)?;
        let result = Self::from_horizon(
            identity,
            ancestry,
            basis,
            attempt,
            memory,
            CompositeComponentEvidence { relational, signal },
        )
        .map_err(Denial::Construction)?;
        Ok(Arc::new(result))
    }
}

fn reserve_horizon_commit_memory(
    request: &ExecutionRequest<'_, '_>,
    extra_bytes: usize,
) -> Result<Option<worth_execution::ExecutionMemoryReservation>, ReadmittedWorldCommitDenial> {
    use ReadmittedWorldCommitDenial as Denial;
    let layout = Layout::new::<[std::sync::atomic::AtomicUsize; 2]>()
        .extend(Layout::new::<CompositeRuntimeWorldCommit>())
        .map_err(|_| Denial::CapacityOverflow)?
        .0
        .pad_to_align();
    let bytes = layout
        .size()
        .checked_add(extra_bytes)
        .and_then(|bytes| u64::try_from(bytes).ok())
        .ok_or(Denial::CapacityOverflow)?;
    request
        .reserve_retained_memory(bytes)
        .map_err(Denial::Request)
}
