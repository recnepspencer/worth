//! Principal lifecycle effects are ordinary declared graph mutations.
//! Native retention alone decides when a retired slot can be reused.
pub use super::super::{
    schema::*,
    workflow::{
        WorkflowAuthoringGrant, WorkflowDocumentOwner, WorkflowGrantGrantee, WorkflowGrantGrantor,
        WorkflowGrantIdentityField,
    },
};
pub use super::{binding::ActorLifecycleBinding, declaration::*};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
pub use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryInvariantMutationTarget,
};
#[path = "handler/candidate.rs"]
pub mod candidate;

pub struct Targets {
    pub document: WorthQueryInvariantMutationTarget<DocumentRetentionSchema, Document>,
    pub mapping: WorthQueryInvariantMutationTarget<DocumentRetentionSchema, ExternalMapping>,
    pub grants:
        Vec<WorthQueryInvariantMutationTarget<DocumentRetentionSchema, WorkflowAuthoringGrant>>,
    pub actor: Option<WorthQueryInvariantMutationTarget<DocumentRetentionSchema, Principal>>,
}
pub struct ActorLifecycleHandler;
impl OperationHandler<DocumentRetentionSchema, ActorLifecycleBinding> for ActorLifecycleHandler {
    fn decide(
        &self,
        input: &ActorLifecycleInput,
        reader: &mut DecisionReader<'_, '_, '_, DocumentRetentionSchema, ActorLifecycleBinding>,
    ) -> Result<Targets, HandlerFailure<ActorLifecycleDenial>> {
        match observe(input, reader) {
            Ok(Some(targets)) => Ok(targets),
            Ok(None) => Err(HandlerFailure::Domain(ActorLifecycleDenial::WrongState)),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }

    fn build_candidate(
        &self,
        input: &ActorLifecycleInput,
        targets: Targets,
        writer: &mut CandidateWriter<'_, DocumentRetentionSchema, ActorLifecycleBinding>,
    ) -> Result<ActorLifecycleChanged, HandlerFailure<ActorLifecycleDenial>> {
        match candidate::apply(input, targets, writer) {
            Ok(()) => Ok(ActorLifecycleChanged),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
}
pub fn observe(
    input: &ActorLifecycleInput,
    reader: &mut DecisionReader<'_, '_, '_, DocumentRetentionSchema, ActorLifecycleBinding>,
) -> Result<Option<Targets>, HandlerExecutionDenial> {
    let actor = reader.resolve_optional_entity(
        select_field::<_, _, _, u64, _, _>(
            RetentionModel,
            Principal,
            PrincipalFacts,
            "PrincipalIdentityField",
        ),
        1_u64,
    )?;
    if input.restore == actor.is_some() {
        return Ok(None);
    }
    if let Some(actor) = &actor {
        // Indexed identity selection supplies the field predicate, not the
        // entity-existence fact required to lower the actual retirement.
        reader
            .reader()
            .require_decision_entity(actor, Principal::reference())
            .map_err(HandlerExecutionDenial::new)?;
    }
    let document = reader.resolve_entity(
        select_field::<_, _, _, String, _, _>(
            RetentionModel,
            Document,
            DocumentFacts,
            "DocumentIdentityField",
        ),
        input.identity.clone(),
    )?;
    let mapping = reader.resolve_entity(
        select_field::<_, _, _, <ExternalIdentityField as RecordSelection>::Value, _, _>(
            RetentionModel,
            ExternalMapping,
            ExternalIdentity,
            "ExternalIdentityField",
        ),
        super::super::operator_identity::operator_identity(),
    )?;
    // The mapping replacement must carry the actual observed field preimage
    // through native effect lowering, not just the mapping's entity identity.
    let expected_status = if input.restore {
        worth_query_decl::facade::authentication::WorthQueryPrincipalMappingStatus::Disabled
    } else {
        worth_query_decl::facade::authentication::WorthQueryPrincipalMappingStatus::Enabled
    };
    if reader.field(
        &mapping,
        select_field::<_, _, _, <MappingStatusField as RecordSelection>::Value, _, _>(
            RetentionModel,
            ExternalMapping,
            ExternalIdentity,
            "MappingStatusField",
        ),
    )? != Some(expected_status)
    {
        return Ok(None);
    }
    let mut grants = Vec::new();
    for key in [
        "workflow-authoring-grant",
        "workflow-instance-start-grant",
        "workflow-advance-grant",
        "workflow-approval-grant",
    ] {
        let grant = reader.resolve_entity(
            select_field::<_, _, _, <WorkflowGrantIdentityField as RecordSelection>::Value, _, _>(
                super::super::program_adoption::WorkflowGrants,
                WorkflowAuthoringGrant,
                super::super::program_adoption::WorkflowAuthoringGrantFacts,
                "WorkflowGrantIdentityField",
            ),
            key.to_owned().into(),
        )?;
        if let Some(actor) = &actor {
            reader
                .reader()
                .require_decision_relation(WorkflowGrantGrantor::reference(), actor, &grant)
                .map_err(HandlerExecutionDenial::new)?;
            reader
                .reader()
                .require_decision_relation(WorkflowGrantGrantee::reference(), actor, &grant)
                .map_err(HandlerExecutionDenial::new)?;
        }
        grants.push(reader.mutation_target(&grant)?);
    }
    if let Some(actor) = &actor {
        reader
            .reader()
            .require_decision_relation(MappingTarget::reference(), &mapping, actor)
            .map_err(HandlerExecutionDenial::new)?;
        reader
            .reader()
            .require_decision_relation(WorkflowDocumentOwner::reference(), actor, &document)
            .map_err(HandlerExecutionDenial::new)?;
    }
    Ok(Some(Targets {
        document: reader.mutation_target(&document)?,
        mapping: reader.mutation_target(&mapping)?,
        grants,
        actor: actor
            .map(|actor| reader.mutation_target(&actor))
            .transpose()?,
    }))
}
