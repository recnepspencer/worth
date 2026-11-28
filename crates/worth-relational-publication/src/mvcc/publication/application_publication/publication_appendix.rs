//! Judge the producer body before a fresh publication-only record is staged.
use super::RelationalInstalledApplicationPublicationAuthority;
use super::RelationalRequiredOutputPublication;
use contracts::mvcc::publication::application_publication::output_meaning::RequiredOutputRolePosture;
use contracts::mvcc::publication::application_publication::output_meaning::RequiredOutputRoleTarget;
use contracts::mvcc::publication::application_publication::producing_implementation::RequiredOutputProducingImplementation;
use contracts::mvcc::transaction::staging::RelationalTransactionStagingDenialOwnerPort as _;
use contracts::transactions::data::intents::mutation_intent::CreateIntent;
use contracts::transactions::data::intents::mutation_intent::EntityMutationIntent;
use contracts::transactions::data::intents::mutation_intent::MutationIntent;
use contracts::transactions::data::outcomes::transaction_commit_error::TransactionCommitError;
use contracts::transactions::data::primitives::EntityReference;
use contracts::transactions::data::primitives::EntitySpec;
use contracts::transactions::data::primitives::TransactionId;
use contracts::transactions::data::primitives::WorkerIntentBatch;
use worth_relational_branch::internal_port::branch::basis::{
    AdmittedRelationalBranchBasis, AdmittedRelationalBranchBasisFieldsPort as _,
    AdmittedRelationalBranchBasisOwnerPort as _,
};
use worth_relational_contracts::internal_port as contracts;
use worth_relational_mutation::internal_port::intent_admission::compose_entity_patches;
use worth_relational_mutation::internal_port::mvcc::transaction::normalized_plan::OwnedNormalizedPlan;
use worth_relational_storage::internal_port::storage::overlay::current_access::CurrentPartitionAccess;

/// A publication appendix can allocate its own single entity. It cannot update
/// a producer record, acquire a relation, or carry an arbitrary effect batch.
/// The caller's receipt owner continues to own the meaning of the entity.
pub struct RelationalPublicationAppendix {
    entity: EntitySpec,
    position: usize,
}
impl RelationalPublicationAppendix {
    pub fn fresh_entity(entity: EntitySpec, position: usize) -> Self {
        Self { entity, position }
    }
}

/// Selectors for adopting a genuine current publication. Neither a role claim
/// nor an implementation descriptor establishes ownership by itself.
pub struct RelationalPublicationAdoptionRequest<'a> {
    pub producer: &'a str,
    pub installed: &'a RelationalInstalledApplicationPublicationAuthority,
    pub previous: &'a RelationalRequiredOutputPublication,
    pub implementation: &'a RequiredOutputProducingImplementation,
    pub roles: &'a [RequiredOutputRoleTarget],
}

pub struct RelationalPublicationBodySelection {
    batch: WorkerIntentBatch,
    adoption: Option<std::sync::Arc<worth_relational_branch::internal_port::history::data::canonical_commit_envelope::required_output_origin::CanonicalRequiredOutputOrigin>>,
    basis: AdmittedRelationalBranchBasis,
}
impl RelationalPublicationBodySelection {
    pub(crate) fn into_parts(
        self,
    ) -> (
        WorkerIntentBatch,
        Option<std::sync::Arc<worth_relational_branch::internal_port::history::data::canonical_commit_envelope::required_output_origin::CanonicalRequiredOutputOrigin>>,
        AdmittedRelationalBranchBasis,
    ){
        (self.batch, self.adoption, self.basis)
    }

    pub fn omitted_appendix(&self) -> bool {
        self.adoption.is_some()
    }
}

/// The judgment allocates no record or symbol identities. A real publication
/// stages the original receipt in its original place and follows the normal
/// canonical plan, retaining that plan's allocation and byte ordering.
pub fn prepare_publication_appendix(
    runtime_instance_id: u64,
    dictionary: &worth_relational_storage::internal_port::runtime::state::subsystems::services::symbol_table::RuntimeSymbolTable,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    basis: &AdmittedRelationalBranchBasis,
    mut body: WorkerIntentBatch,
    content: &worth_relational_storage::internal_port::content::attachments::RelationalContentAttachments,
    appendix: RelationalPublicationAppendix,
    adoption: Option<RelationalPublicationAdoptionRequest<'_>>,
) -> Result<RelationalPublicationBodySelection, TransactionCommitError> {
    if appendix.position > body.intents.len() {
        return Err(
            contracts::transactions::data::outcomes::transaction_commit_error::origin_denial(
                "publication appendix position is outside its body",
            ),
        );
    }
    let prior = adoption
        .as_ref()
        .map(|request| std::sync::Arc::clone(&request.previous.origin));
    let selected =
        worth_relational_branch::internal_port::branch::root_selection::SelectedRelationalBranchState::from_admitted_basis(basis);
    let omitted = match adoption {
        Some(adoption)
            if basis.is_current()
                && content.is_empty()
                && adoption.previous.runtime_instance_id == runtime_instance_id
                && adoption.previous.origin.producer == adoption.producer
                && adoption.previous.origin.meaning.implementation == *adoption.implementation
                && adoption.previous.matches_current_ownership_at(
                    execution,
                    adoption.installed,
                    basis,
                )? =>
        {
            worth_relational_storage::internal_port::storage::residency::head_probe::probe_head(
                execution, &selected.with_symbol_admission(dictionary), |partitions| {
                    let read = worth_relational_branch::internal_port::branch::selected_read::SelectedRelationalBranchRead::in_round(&selected, partitions);
                    execution.run_native_with_checkpoint(|context| -> Result<bool, TransactionCommitError> {
                        if !matches_live_members(context, &read, &adoption, execution.allocation_policy())? { return Ok(false); }
                        let schema = basis.owner_inner().root.retained_schema_authority();
                        let plans = schema.aspect_plans();
                        body_is_unchanged(execution, context, &body, &read, plans)
                    }).map_err(super::custody::execution_stop)?.0
                },
            ).map_err(|failure| worth_relational_branch::internal_port::authority::commit::preparation::storage_denial::storage_read_denial(basis, failure))??
        }
        _ => false,
    };
    if !omitted {
        body.intents.insert(
            appendix.position,
            MutationIntent::Create(CreateIntent::Entity(appendix.entity)),
        );
    }
    Ok(RelationalPublicationBodySelection {
        batch: body,
        adoption: if omitted { prior } else { None },
        basis: basis.clone(),
    })
}

fn body_is_unchanged(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: &mut worth_execution::MapKernelContext<'_, '_>,
    body: &WorkerIntentBatch,
    read: &impl CurrentPartitionAccess,
    plans: &contracts::schema::data::AspectContractPlanCatalog,
) -> Result<bool, TransactionCommitError> {
    use contracts::transactions::data::intents::mutation_intent::RelationMutationIntent;
    use worth_relational_mutation::internal_port::authority::mutation::intents::entity_aspect_preparation::{prepare_fields, prepare_portable};

    let mut patches = 0;
    for intent in &body.intents {
        contracts::execution::request_stage::checkpoint(context, 1)
            .map_err(super::custody::execution_stop)?;
        match intent {
            MutationIntent::Entity(
                EntityMutationIntent::UpdateFields(_) | EntityMutationIntent::ApplyAspectPatch(_),
            ) => patches += 1,
            MutationIntent::Entity(EntityMutationIntent::Revalidate(_))
            | MutationIntent::Relation(RelationMutationIntent::Revalidate(_)) => {}
            _ => return Ok(false),
        }
    }

    // Omission judges the same composed writes as staging. Keep the original
    // body in custody so a changing proposal stages its receipt at the authored position.
    let mut composed;
    let intents = if patches > 1 {
        composed = OwnedNormalizedPlan::copy_batches(
            TransactionId(0),
            std::slice::from_ref(body),
            execution,
        )?;
        compose_entity_patches(&mut composed, read, plans, execution)?;
        &composed.plan().merged_intents
    } else {
        &body.intents
    };
    for intent in intents {
        contracts::execution::request_stage::checkpoint(context, 1)
            .map_err(super::custody::execution_stop)?;
        let prepared = match intent {
            MutationIntent::Entity(EntityMutationIntent::UpdateFields(intent)) => {
                prepare_fields(execution, intent, read, plans)?
            }
            MutationIntent::Entity(EntityMutationIntent::ApplyAspectPatch(intent)) => {
                prepare_portable(execution, intent, read, plans)?
            }
            // Staging still validates revalidation identities and invariants.
            _ => continue,
        };
        if prepared.changes_state(context)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn matches_live_members(
    context: &mut worth_execution::MapKernelContext<'_, '_>,
    read: &impl CurrentPartitionAccess,
    request: &RelationalPublicationAdoptionRequest<'_>,
    policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
) -> Result<bool, TransactionCommitError> {
    let members = &request.previous.origin.members;
    let mut seen = worth_execution::ExecutionArrayBuilder::allocate(members.len(), policy)
        .map_err(allocation_stop)?;
    let mut live = 0;
    for member in members {
        contracts::execution::request_stage::checkpoint(context, 1)
            .map_err(super::custody::execution_stop)?;
        live += usize::from(member.posture != RequiredOutputRolePosture::Retire);
        seen.push(std::cell::Cell::new(false))
            .map_err(allocation_stop)?;
    }
    if request.roles.len() != live {
        return Ok(false);
    }
    let seen = seen.seal().map_err(allocation_stop)?;
    for role in request.roles {
        contracts::execution::request_stage::checkpoint(
            context,
            (usize::BITS - members.len().leading_zeros()) as u64 + 1,
        )
        .map_err(super::custody::execution_stop)?;
        let EntityReference::Existing(id) = role.target else {
            return Ok(false);
        };
        let Ok(index) = members.binary_search_by_key(&id, |member| member.id) else {
            return Ok(false);
        };
        if seen[index].replace(true) {
            return Ok(false);
        }
        let old = &members[index];
        contracts::execution::request_stage::checkpoint(
            context,
            role.role
                .len()
                .saturating_add(role.entity_name.len())
                .saturating_add(old.role.len())
                .saturating_add(old.entity_name.len())
                .saturating_add(1) as u64,
        )
        .map_err(super::custody::execution_stop)?;
        if old.posture == RequiredOutputRolePosture::Retire
            || role.posture != RequiredOutputRolePosture::Preserve
            || role.kind != old.kind
            || role.role != old.role
            || role.entity_name != old.entity_name
        {
            return Ok(false);
        }
        let Some(partition) = read.get_current_partition(id.partition_id) else {
            return Ok(false);
        };
        let Some(row) = partition.entity_arena().get(&id) else {
            return Ok(false);
        };
        if !row.is_live()
            || row.kind_id() != Some(old.kind)
            || partition
                .entity_arena()
                .current_metadata_at(id.slot_index())
                .map(|m| m.effective_at)
                != Some(old.after_write)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

fn allocation_stop(cause: worth_execution::ExecutionAllocationDenial) -> TransactionCommitError {
    TransactionCommitError::conflict(
        contracts::mvcc::transaction::staging::RelationalTransactionStagingDenial::from(cause)
            .into_conflict(),
    )
}

#[doc(hidden)]
pub trait RelationalPublicationBodySelectionOwnerPort: Sized {
    fn into_parts(
        self,
    ) -> (
        WorkerIntentBatch,
        Option<std::sync::Arc<worth_relational_branch::internal_port::history::data::canonical_commit_envelope::required_output_origin::CanonicalRequiredOutputOrigin>>,
        AdmittedRelationalBranchBasis,
    );
}

impl RelationalPublicationBodySelectionOwnerPort for RelationalPublicationBodySelection {
    fn into_parts(
        self,
    ) -> (
        WorkerIntentBatch,
        Option<std::sync::Arc<worth_relational_branch::internal_port::history::data::canonical_commit_envelope::required_output_origin::CanonicalRequiredOutputOrigin>>,
        AdmittedRelationalBranchBasis,
    ){
        self.into_parts()
    }
}
