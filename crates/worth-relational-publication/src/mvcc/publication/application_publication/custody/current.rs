//! Current custody is readmitted from Native's durable roster, without history.
use worth_relational_contracts::internal_port as contracts;
use worth_relational_branch::internal_port::branch::basis::{AdmittedRelationalBranchBasis, AdmittedRelationalBranchBasisOwnerPort as _};
use contracts::mvcc::publication::application_publication::output_meaning::RequiredOutputPublicationMeaningOwnerPort as _;
use super::*;
use contracts::execution::request_stage::checkpoint;
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::required_output_origin::CanonicalRequiredOutputOrigin;
use contracts::identity::data::primitives::KindId;
use contracts::publication::data::authored_retirement_refusal::AuthoredRetirementRefusal as Cause;
use contracts::publication::data::publication_error::PublicationError;
use worth_relational_branch::internal_port::publication::ownership::read::roster::CurrentPublicationRoster;
use worth_relational_storage::internal_port::storage::overlay::current_access::CurrentPartitionAccess;
use contracts::transactions::data::outcomes::transaction_commit_error::TransactionCommitError;
use contracts::transactions::data::primitives::EntityReference;
use contracts::transactions::data::primitives::RecordRef;
use worth_execution::ExecutionRequest;
pub mod comparison;

#[allow(clippy::too_many_arguments)]
pub(super) fn readmit(
    execution: &ExecutionRequest<'_, '_>,
    installed: &super::super::RelationalInstalledApplicationPublicationAuthority,
    basis: &worth_relational_branch::internal_port::branch::basis::AdmittedRelationalBranchBasis,
    producer: &str,
    dependency: &[u8; 32],
    meaning: &contracts::mvcc::publication::application_publication::output_meaning::RequiredOutputPublicationMeaning,
    roles: &[contracts::mvcc::publication::application_publication::output_meaning::RequiredOutputRoleTarget],
) -> Result<RelationalRequiredOutputPublication, TransactionCommitError> {
    let refuse = |subject| {
        TransactionCommitError::publication(PublicationError::authored_retirement(
            Cause::CorruptPublication,
            RecordRef::Entity(subject),
        ))
    };
    let roster = crate::publication::ownership::select_current(
        execution,
        basis,
        &[RecordRef::Entity(meaning.source_scope)],
    )?;
    let (origin, ordinal) = roster
        .coordinates()
        .find(|(origin, _)| origin.meaning.same_route(meaning))
        .ok_or_else(|| refuse(meaning.source_scope))?;
    let result = execution
        .run_native_with_checkpoint(|context| {
            super::description::charge(context, origin, producer, meaning, roles.len())?;
            let kind = installed.source_scope_ownership.scope_kind(producer);
            if !kind.is_some_and(|kind| owner_matches(installed, basis, &roster, origin, kind))
                || origin.producer != producer
                || origin.dependency_identity.bytes() != dependency
                || &origin.meaning != meaning
                || roles.len() != origin.members.len()
            {
                return Err(refuse(meaning.source_scope));
            }
            super::description::require(
                context,
                origin,
                producer,
                dependency,
                meaning,
                roles.iter().map(|role| super::RecordedRequiredOutputRole {
                    role: &role.role,
                    entity_name: &role.entity_name,
                    kind: role.kind,
                    posture: role.posture,
                    entity: match role.target {
                        EntityReference::Existing(entity) => Some(entity),
                        _ => None,
                    },
                }),
            )?
            .map_err(refuse)?;
            Ok(())
        })
        .map_err(execution_stop)?
        .0;
    result?;
    let origin = Arc::clone(origin);
    Ok(issue(installed, basis, roster, origin, ordinal))
}

/// The runtime and its scoped preparation port use this one current-custody owner.
pub fn readmit_successor(
    runtime_instance_id: u64,
    execution: &ExecutionRequest<'_, '_>,
    installed: &super::super::RelationalInstalledApplicationPublicationAuthority,
    basis: &AdmittedRelationalBranchBasis,
    running_producer: &str,
    meaning: &contracts::mvcc::publication::application_publication::output_meaning::RequiredOutputPublicationMeaning,
) -> Result<Option<RelationalRequiredOutputPublication>, TransactionCommitError> {
    let Some(kind) = installed
        .source_scope_ownership
        .scope_kind(running_producer)
    else {
        return Ok(None);
    };
    if installed.runtime_instance_id != runtime_instance_id
        || basis.descriptor().runtime_instance_id() != runtime_instance_id
        || !basis.is_current()
    {
        return Err(
            contracts::transactions::data::outcomes::transaction_commit_error::origin_denial(
                "foreign current publication owner",
            ),
        );
    }
    installed
        .owned_output_at(
            execution,
            basis,
            &meaning.family,
            meaning.source_scope,
            meaning.source_partition.bytes(),
        )
        .and_then(|publication| match publication {
            Some(publication)
                if installed
                    .source_scope_ownership
                    .scope_kind(publication.producer())
                    != Some(kind) =>
            {
                Err(TransactionCommitError::publication(
                    PublicationError::authored_retirement(
                        Cause::CorruptPublication,
                        RecordRef::Entity(meaning.source_scope),
                    ),
                ))
            }
            publication => Ok(publication),
        })
}

impl super::super::RelationalInstalledApplicationPublicationAuthority {
    /// The exact Native-owned publication of a route at the admitted image.
    pub fn owned_output_at(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        basis: &AdmittedRelationalBranchBasis,
        family: &str,
        scope: contracts::identity::data::record_ids::EntityId,
        partition: &[u8; 32],
    ) -> Result<Option<RelationalRequiredOutputPublication>, TransactionCommitError> {
        let mut selected = None;
        self.visit_owned_outputs(execution, basis, family, scope, Some(partition), |output| {
            selected = Some(output);
        })?;
        Ok(selected)
    }

    /// The selected publications of a family at the admitted source scope.
    pub fn owned_outputs_at(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        basis: &AdmittedRelationalBranchBasis,
        family: &str,
        scope: contracts::identity::data::record_ids::EntityId,
    ) -> Result<Vec<RelationalRequiredOutputPublication>, TransactionCommitError> {
        let mut selected = Vec::new();
        self.visit_owned_outputs(execution, basis, family, scope, None, |output| {
            selected.push(output);
        })?;
        Ok(selected)
    }

    fn visit_owned_outputs(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        basis: &AdmittedRelationalBranchBasis,
        family: &str,
        scope: contracts::identity::data::record_ids::EntityId,
        partition: Option<&[u8; 32]>,
        mut visit: impl FnMut(RelationalRequiredOutputPublication),
    ) -> Result<(), TransactionCommitError> {
        if basis.descriptor().runtime_instance_id() != self.runtime_instance_id {
            return Err(
                contracts::transactions::data::outcomes::transaction_commit_error::origin_denial(
                    "foreign selected publication owner",
                ),
            );
        }
        self.require_current_ownership_storage(basis, scope)?;
        basis
            .demand_head_partition(execution, scope.partition_id)
            .map_err(|failure| {
                worth_relational_branch::internal_port::authority::commit::preparation::storage_denial::storage_read_denial(basis, failure)
            })?;
        if !basis
            .get_current_partition(scope.partition_id)
            .and_then(|head| head.entity_arena().get(&scope))
            .is_some_and(|slot| slot.is_live())
        {
            return Ok(());
        }
        let roster = crate::publication::ownership::select_current(
            execution,
            basis,
            &[RecordRef::Entity(scope)],
        )?;
        execution
            .run_native_with_checkpoint(|context| {
                for (origin, ordinal) in roster.coordinates() {
                    checkpoint(
                        context,
                        (origin.meaning.family.len() + family.len() + 1) as u64,
                    )
                    .map_err(execution_stop)?;
                    if origin.meaning.family != family
                        || origin.meaning.source_scope != scope
                        || partition.is_some_and(|partition| {
                            origin.meaning.source_partition.bytes() != partition
                        })
                    {
                        continue;
                    }
                    checkpoint(context, (origin.producer.len() + 96) as u64)
                        .map_err(execution_stop)?;
                    let valid = self
                        .source_scope_ownership
                        .scope_kind(&origin.producer)
                        .is_some_and(|kind| owner_matches(self, basis, &roster, origin, kind));
                    if !valid {
                        return Err(TransactionCommitError::publication(
                            PublicationError::authored_retirement(
                                Cause::CorruptPublication,
                                RecordRef::Entity(scope),
                            ),
                        ));
                    }
                    visit(issue(
                        self,
                        basis,
                        Arc::clone(&roster),
                        Arc::clone(origin),
                        ordinal,
                    ));
                    if partition.is_some() {
                        break;
                    }
                }
                Ok(())
            })
            .map_err(execution_stop)?
            .0
    }
}

fn owner_matches(
    installed: &super::super::RelationalInstalledApplicationPublicationAuthority,
    basis: &AdmittedRelationalBranchBasis,
    roster: &CurrentPublicationRoster,
    origin: &CanonicalRequiredOutputOrigin,
    kind: KindId,
) -> bool {
    installed.runtime_instance_id == basis.descriptor().runtime_instance_id()
        && roster.basis.as_ref() == Some(basis.descriptor())
        && origin.source_scope_owned
        && installed
            .source_scope_ownership
            .scope_kind(&origin.producer)
            == Some(kind)
        && basis
            .get_current_partition(origin.meaning.source_scope.partition_id)
            .and_then(|partition| partition.entity_arena().get(&origin.meaning.source_scope))
            .is_some_and(|row| row.is_live() && row.kind_id() == Some(kind))
}

fn issue(
    installed: &super::super::RelationalInstalledApplicationPublicationAuthority,
    basis: &AdmittedRelationalBranchBasis,
    roster: Arc<CurrentPublicationRoster>,
    origin: Arc<CanonicalRequiredOutputOrigin>,
    ordinal: usize,
) -> RelationalRequiredOutputPublication {
    RelationalRequiredOutputPublication {
        runtime_instance_id: installed.runtime_instance_id,
        authority: installed
            .authority
            .seal_required_output_publication_at(origin.commit.commit_id.0, ordinal),
        evidence: worth_relational_branch::internal_port::publication::ownership::evidence::PublicationEvidence::Current(roster.into()),
        origin,
        readmitted_at: Some(basis.clone()),
    }
}
