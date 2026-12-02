//! Install the authored prefix's actual posture without inventing a retirement.
use super::*;
use crate::mvcc::publication::application_publication::CoupledSource;
use crate::mvcc::publication::application_publication::RelationalAuthoredRetirement;
use crate::mvcc::publication::application_publication::RelationalCoupledAuthoredPublication;
use contracts::publication::data::publication_error::PublicationErrorOwnerPort as _;
use contracts::transactions::data::outcomes::created_entity_bindings::CommitCreatedEntityBindings;
use contracts::transactions::data::outcomes::created_relation_bindings::CommitCreatedRelationBindings;
use contracts::transactions::data::primitives::RecordRef;
use std::sync::Arc;
use worth_execution::{ExecutionResourceLease, MapKernelContext};
use worth_relational_branch::internal_port::branch::basis::{
    AdmittedRelationalBranchBasis, AdmittedRelationalBranchBasisFieldsPort as _,
};
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::CanonicalCommitEnvelopeBodyFieldsPort as _;
use worth_relational_branch::internal_port::history::data::required_output_positions::RequiredOutputPublicationPositions;
use worth_relational_contracts::internal_port as contracts;
use worth_relational_storage::internal_port::storage::overlay::working_state::WorkingState;

#[allow(clippy::too_many_arguments)]
pub(super) fn install_empty(
    envelope: &mut CanonicalCommitEnvelopeBody,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &crate::publication::ownership::required_output_origin::history_request::OutputPreparationRequest<'_, '_, '_>,
    basis: &AdmittedRelationalBranchBasis,
    created: &CommitCreatedEntityBindings,
    created_relations: &CommitCreatedRelationBindings,
    state: &WorkingState,
    installed: crate::mvcc::publication::application_publication::RelationalInstalledApplicationPublicationAuthority,
    group: &RelationalCoupledAuthoredPublication,
    lease: Option<&ExecutionResourceLease<'_>>,
    validated_history: &mut OutputOriginHistory,
    context: &mut MapKernelContext<'_, '_>,
) -> Result<RequiredOutputPublicationPositions, TransactionCommitError> {
    let custody = &group.binding.owners;
    if let Some(plan) = custody.source.restoration() {
        return super::authored_restoration_install::install(
            envelope,
            runtime,
            basis,
            created,
            created_relations,
            state,
            installed,
            group.binding.retirement_admission.as_deref(),
            plan,
            lease,
            validated_history,
            context,
        );
    }
    if let (
        CoupledSource::Retirement {
            anchor,
            birth,
            co_anchors,
            roles,
        }
        | CoupledSource::MemberEditRetirement {
            anchor,
            birth,
            co_anchors,
            roles,
            ..
        },
        Some(admission),
    ) = (&custody.source, &group.binding.retirement_admission)
    {
        return super::authored_cascade_install::install(
            envelope,
            execution,
            runtime,
            basis,
            created,
            created_relations,
            state,
            installed,
            admission,
            RelationalAuthoredRetirement {
                anchor: *anchor,
                owned_members: false,
                birth: *birth,
                co_anchors: co_anchors.clone(),
                roles: roles.clone(),
                before: custody.before.clone(),
                publications: custody.retirements.clone(),
            },
            lease,
            validated_history,
            context,
        );
    }
    Ok(basis
        .owner_inner()
        .root
        .output_publication_positions
        .clone())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn install(
    envelope: &mut CanonicalCommitEnvelopeBody,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &crate::publication::ownership::required_output_origin::history_request::OutputPreparationRequest<'_, '_, '_>,
    basis: &AdmittedRelationalBranchBasis,
    created: &CommitCreatedEntityBindings,
    created_relations: &CommitCreatedRelationBindings,
    state: &WorkingState,
    installed: crate::mvcc::publication::application_publication::RelationalInstalledApplicationPublicationAuthority,
    group: &RelationalCoupledAuthoredPublication,
    lease: Option<&ExecutionResourceLease<'_>>,
    validated_history: &mut OutputOriginHistory,
    context: &mut MapKernelContext<'_, '_>,
) -> Result<coupled_authored::CanonicalCoupledAuthoredSources, TransactionCommitError> {
    use coupled_authored::CanonicalCoupledAuthoredSources as Sources;
    let custody = &group.binding.owners;
    match &custody.source {
        CoupledSource::Edit(source) => Ok(Sources::Edit {
            sources: std::iter::once(*source)
                .chain(group.stages.iter().map(|stage| stage.source))
                .collect(),
        }),
        // History records the coupled sources and their participants, not the
        // authority that admitted them: a settlement's is an Edit's record. The
        // World's commit parent edges record that the commit settled a merge.
        CoupledSource::Settlement { sources } => Ok(Sources::Edit {
            sources: sources
                .iter()
                .copied()
                .chain(group.stages.iter().map(|stage| stage.source))
                .collect(),
        }),
        CoupledSource::Restoration { plan, .. }
        | CoupledSource::MemberEditRestoration { plan, .. } => {
            super::authored_restoration_install::install(
                envelope,
                runtime,
                basis,
                created,
                created_relations,
                state,
                installed,
                group.binding.retirement_admission.as_deref(),
                plan,
                lease,
                validated_history,
                context,
            )?;
            let prefix = (*envelope.owner_authored_cascade_restoration_mut())
                .take()
                .expect("Native installed authored source restoration");
            if custody.source.is_member_edit() {
                Ok(Sources::MemberEditRestoration {
                    prefix,
                    sources: std::iter::once(custody.source.subject())
                        .chain(group.stages.iter().map(|stage| stage.source))
                        .collect(),
                })
            } else {
                Ok(Sources::Restoration {
                    prefix,
                    later: group.stages.iter().map(|stage| stage.source).collect(),
                })
            }
        }
        CoupledSource::Retirement {
            anchor,
            birth,
            co_anchors,
            ..
        }
        | CoupledSource::MemberEditRetirement {
            anchor,
            birth,
            co_anchors,
            ..
        } => {
            if group.binding.retirement_admission.is_some() {
                install_empty(
                    envelope,
                    execution,
                    runtime,
                    basis,
                    created,
                    created_relations,
                    state,
                    installed,
                    group,
                    lease,
                    validated_history,
                    context,
                )?;
            } else {
                require_authored_sources(envelope, *anchor, co_anchors, context)?;
                (*envelope.owner_authored_cascade_retirement_mut()) =
                    Some(Arc::new(CanonicalAuthoredRetirement {
                        _decoded_memory: None,
                        anchor: *anchor,
                        owned_members: false,
                        birth: *birth,
                        co_anchors: co_anchors.clone(),
                        publications: Vec::new(),
                    }));
            }
            let prefix = (*envelope.owner_authored_cascade_retirement_mut())
                .take()
                .expect("Native installed authored source retirement");
            if custody.source.is_member_edit() {
                Ok(Sources::MemberEditRetirement {
                    prefix,
                    sources: std::iter::once(custody.source.subject())
                        .chain(group.stages.iter().map(|stage| stage.source))
                        .collect(),
                })
            } else {
                Ok(Sources::Retirement {
                    prefix,
                    later: group.stages.iter().map(|stage| stage.source).collect(),
                })
            }
        }
    }
}

fn require_authored_sources(
    envelope: &CanonicalCommitEnvelopeBody,
    anchor: contracts::identity::data::record_ids::EntityId,
    co_anchors: &[(
        contracts::identity::data::record_ids::EntityId,
        contracts::history::data::coordinates::CommitId,
    )],
    context: &mut MapKernelContext<'_, '_>,
) -> Result<(), TransactionCommitError> {
    use contracts::publication::{
        data::{
            authored_retirement_refusal::AuthoredRetirementRefusal as Cause,
            publication_error::PublicationError,
        },
        patch::data::RecordStructuralChange as Change,
    };
    let anchors = std::iter::once(anchor)
        .chain(co_anchors.iter().map(|(id, _)| *id))
        .collect::<Vec<_>>();
    for id in &anchors {
        contracts::execution::request_stage::checkpoint(
            context,
            envelope.patch.authoritative_record_patches.len() as u64 + 1,
        )
        .map_err(origin_request)?;
        if !envelope
            .patch
            .authoritative_record_patches
            .iter()
            .any(|p| p.target == RecordRef::Entity(*id) && p.structural_change == Change::Deleted)
        {
            return Err(TransactionCommitError::publication(
                PublicationError::authored_retirement(Cause::MissingMember, RecordRef::Entity(*id)),
            ));
        }
    }
    for patch in &envelope.patch.authoritative_record_patches {
        contracts::execution::request_stage::checkpoint(context, anchors.len() as u64 + 1)
            .map_err(origin_request)?;
        if let RecordRef::Entity(id) = patch.target
            && patch.structural_change == Change::Deleted
            && !anchors.contains(&id)
        {
            return Err(TransactionCommitError::publication(
                PublicationError::authored_retirement(Cause::ExtraEntity, RecordRef::Entity(id)),
            ));
        }
    }
    Ok(())
}
