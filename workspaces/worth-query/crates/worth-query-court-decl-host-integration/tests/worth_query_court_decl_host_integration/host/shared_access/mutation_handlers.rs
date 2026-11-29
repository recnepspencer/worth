//! Operation handlers and application program declaration for the shared-access court.

use super::schema::{ProjectGrantAspect, ProjectStateAspect, SharedModel};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_decl::facade::{application_program::*, authentication::WorthQueryPrincipalMappingStatus};
use worth_query_host::facade::shared_access::{ScopeGrantAction, ScopeGrantDisclosure, ScopeGrantPurpose};
use worth_query_host::facade::{
    application_contribution::{WorthQueryApplicationContribution, WorthQueryApplicationContributionSetup},
    primary_graph::{
        CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
        WorthQueryApplicationEntityKey, WorthQueryInvariantMutationTarget, WorthQueryOperationDurableCapability,
        WorthQueryPrimaryGraphInstallationDenial,
    },
};

use super::alias_shift_contract::{AliasCompletion, SetProjectAliasBinding, SetProjectAliasHandler};
use super::mutations::{
    GrantProjectAccessBinding, GrantProjectDecision, GrantProjectInput, RevokeProjectAccessBinding, RevokeProjectInput,
    WriteProjectInput, WriteProjectVersionBinding, OWNER_PRINCIPAL_ID,
};
use super::query::{ProjectUpdatedEffect, ProjectUpdatedNotice};
use super::schema::{
    ExternalIdentityField, GrantModeField, GrantResource, Grantee, Grantor, MappingStatusField, MappingTarget,
    PrincipalIdField, Project, ProjectGrant, SharedProjectSchema, SharedProjectSurface,
};

pub struct WriteProjectHandler;
impl OperationHandler<SharedProjectSchema, WriteProjectVersionBinding> for WriteProjectHandler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[
            WorthQueryOperationDurableCapability::RelationalMutation,
            WorthQueryOperationDurableCapability::ExternalEmission,
        ])
    }
    fn decide(
        &self,
        input: &WriteProjectInput,
        reader: &mut DecisionReader<'_, '_, '_, SharedProjectSchema, WriteProjectVersionBinding>,
    ) -> Result<WorthQueryInvariantMutationTarget<SharedProjectSchema, Project>, HandlerFailure<()>> {
        let project = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(SharedModel, Project, ProjectStateAspect, "ProjectKey"),
            input.project_key.clone(),
        ) {
            Ok(p) => p,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        if let Err(cause) = reader.field(
            &project,
            select_field::<_, _, _, u64, _, _>(SharedModel, Project, ProjectStateAspect, "ProjectVersion"),
        ) {
            return Err(HandlerFailure::Execution(cause));
        }
        match reader.mutation_target(&project) {
            Ok(target) => Ok(target),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &WriteProjectInput,
        target: WorthQueryInvariantMutationTarget<SharedProjectSchema, Project>,
        writer: &mut CandidateWriter<'_, SharedProjectSchema, WriteProjectVersionBinding>,
    ) -> Result<u64, HandlerFailure<()>> {
        let entity = match writer.projected_entity(&target) {
            Ok(e) => e,
            Err(cause) => return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(cause))),
        };
        if let Err(cause) = writer.write_field(
            &entity,
            select_field::<_, _, _, u64, _, _>(SharedModel, Project, ProjectStateAspect, "ProjectVersion"),
            input.next_version,
        ) {
            return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(cause)));
        }
        if let Err(cause) = writer
            .emit(ProjectUpdatedEffect::reference(), ProjectUpdatedNotice { project_key: input.project_key.clone() })
        {
            return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(cause)));
        }
        Ok(input.next_version)
    }
}

pub struct GrantProjectHandler;
impl OperationHandler<SharedProjectSchema, GrantProjectAccessBinding> for GrantProjectHandler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[WorthQueryOperationDurableCapability::RelationalMutation])
    }
    fn decide(
        &self,
        input: &GrantProjectInput,
        reader: &mut DecisionReader<'_, '_, '_, SharedProjectSchema, GrantProjectAccessBinding>,
    ) -> Result<GrantProjectDecision, HandlerFailure<()>> {
        let owner = match reader.resolve_entity(
            select_field::<_, _, _, u64, _, _>(
                SharedModel,
                super::schema::Principal,
                super::schema::PrincipalIdentityAspect,
                "PrincipalIdField",
            ),
            OWNER_PRINCIPAL_ID,
        ) {
            Ok(p) => p,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        let grantee = resolve_enabled_grantee(reader, input)?;
        let project = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(SharedModel, Project, ProjectStateAspect, "ProjectKey"),
            input.project_key.clone(),
        ) {
            Ok(p) => p,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        let (owner, grantee, project) = match (
            reader.mutation_target(&owner),
            reader.mutation_target(&grantee),
            reader.mutation_target(&project),
        ) {
            (Ok(o), Ok(g), Ok(p)) => (o, g, p),
            (Err(c), _, _) | (_, Err(c), _) | (_, _, Err(c)) => return Err(HandlerFailure::Execution(c)),
        };
        Ok(GrantProjectDecision { owner, grantee, project })
    }
    fn build_candidate(
        &self,
        input: &GrantProjectInput,
        decision: GrantProjectDecision,
        writer: &mut CandidateWriter<'_, SharedProjectSchema, GrantProjectAccessBinding>,
    ) -> Result<u64, HandlerFailure<()>> {
        let owner = match writer.projected_entity(&decision.owner) {
            Ok(e) => e,
            Err(c) => return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(c))),
        };
        let grantee = match writer.projected_entity(&decision.grantee) {
            Ok(e) => e,
            Err(c) => return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(c))),
        };
        let project = match writer.projected_entity(&decision.project) {
            Ok(e) => e,
            Err(c) => return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(c))),
        };
        let key = WorthQueryApplicationEntityKey::new(input.grant_id.clone()).unwrap();
        let grant = match writer.create_entity(ProjectGrant::reference(), key) {
            Ok(e) => e,
            Err(c) => return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(c))),
        };
        let res = init_grant_fields(writer, &grant, input).and_then(|()| {
            writer
                .link(Grantor::reference(), format!("grantor-{}", input.grant_id), &owner, &grant)
                .and_then(|()| {
                    writer.link(Grantee::reference(), format!("grantee-{}", input.grant_id), &grantee, &grant)
                })
                .and_then(|()| {
                    writer.link(GrantResource::reference(), format!("resource-{}", input.grant_id), &grant, &project)
                })
        });
        match res {
            Ok(()) => Ok(1),
            Err(c) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(c))),
        }
    }
}

fn resolve_enabled_grantee(
    reader: &mut DecisionReader<'_, '_, '_, SharedProjectSchema, GrantProjectAccessBinding>,
    input: &GrantProjectInput,
) -> Result<
    worth_query_host::facade::primary_graph::WorthQueryInvariantEntityIdentity<
        SharedProjectSchema,
        super::schema::Principal,
    >,
    HandlerFailure<()>,
> {
    let ext = input.grantee.clone();
    let mapping = reader
        .resolve_entity(
            select_field::<_, _, _, <ExternalIdentityField as RecordSelection>::Value, _, _>(
                SharedModel,
                super::schema::ExternalMapping,
                super::schema::ExternalIdentityAspect,
                "ExternalIdentityField",
            ),
            ext,
        )
        .map_err(|_| HandlerFailure::Domain(()))?;
    let status = reader
        .field(
            &mapping,
            select_field::<_, _, _, <MappingStatusField as RecordSelection>::Value, _, _>(
                SharedModel,
                super::schema::ExternalMapping,
                super::schema::ExternalIdentityAspect,
                "MappingStatusField",
            ),
        )
        .map_err(HandlerFailure::Execution)?;
    if status != Some(WorthQueryPrincipalMappingStatus::Enabled) {
        return Err(HandlerFailure::Domain(()));
    }
    let mut targets =
        reader.relations_from(MappingTarget::reference(), &mapping).map_err(|_| HandlerFailure::Domain(()))?;
    if targets.len() != 1 {
        return Err(HandlerFailure::Domain(()));
    }
    Ok(targets.pop().unwrap().into_to())
}

fn init_grant_fields(
    writer: &mut CandidateWriter<'_, SharedProjectSchema, GrantProjectAccessBinding>,
    grant: &worth_query_host::facade::primary_graph::WorthQueryApplicationEffectEntity<
        SharedProjectSchema,
        ProjectGrant,
    >,
    input: &GrantProjectInput,
) -> Result<(), worth_query_host::facade::primary_graph::WorthQueryApplicationAttemptDenial> {
    writer.initialize_field(
        grant,
        select_field::<_, _, _, String, _, _>(SharedModel, ProjectGrant, ProjectGrantAspect, "GrantId"),
        input.grant_id.clone(),
    )?;
    writer.initialize_field(
        grant,
        select_field::<_, _, _, ScopeGrantAction, _, _>(SharedModel, ProjectGrant, ProjectGrantAspect, "GrantAction"),
        ScopeGrantAction::Access,
    )?;
    writer.initialize_field(
        grant,
        select_field::<_, _, _, ScopeGrantPurpose, _, _>(SharedModel, ProjectGrant, ProjectGrantAspect, "GrantPurpose"),
        ScopeGrantPurpose::Shared,
    )?;
    writer.initialize_field(
        grant,
        select_field::<_, _, _, ScopeGrantDisclosure, _, _>(
            SharedModel,
            ProjectGrant,
            ProjectGrantAspect,
            "GrantDisclosure",
        ),
        ScopeGrantDisclosure::ScopeView,
    )?;
    writer.initialize_field(
        grant,
        select_field::<_, _, _, <GrantModeField as RecordSelection>::Value, _, _>(
            SharedModel,
            ProjectGrant,
            ProjectGrantAspect,
            "GrantMode",
        ),
        input.mode,
    )?;
    writer.initialize_field(
        grant,
        select_field::<_, _, _, bool, _, _>(SharedModel, ProjectGrant, ProjectGrantAspect, "GrantActive"),
        true,
    )?;
    writer.initialize_field(
        grant,
        select_field::<_, _, _, String, _, _>(SharedModel, ProjectGrant, ProjectGrantAspect, "GrantWorkflow"),
        input.project_key.clone(),
    )?;
    writer.initialize_field(
        grant,
        select_field::<_, _, _, u64, _, _>(SharedModel, ProjectGrant, ProjectGrantAspect, "GrantNotBefore"),
        0_u64,
    )?;
    writer.initialize_field(
        grant,
        select_field::<_, _, _, u64, _, _>(SharedModel, ProjectGrant, ProjectGrantAspect, "GrantNotAfter"),
        u64::MAX,
    )?;
    writer.initialize_field(
        grant,
        select_field::<_, _, _, u64, _, _>(SharedModel, ProjectGrant, ProjectGrantAspect, "GrantDelegationLimit"),
        0_u64,
    )
}

pub struct RevokeProjectHandler;
impl OperationHandler<SharedProjectSchema, RevokeProjectAccessBinding> for RevokeProjectHandler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[WorthQueryOperationDurableCapability::RelationalMutation])
    }
    fn decide(
        &self,
        input: &RevokeProjectInput,
        reader: &mut DecisionReader<'_, '_, '_, SharedProjectSchema, RevokeProjectAccessBinding>,
    ) -> Result<WorthQueryInvariantMutationTarget<SharedProjectSchema, ProjectGrant>, HandlerFailure<()>> {
        let grant = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(SharedModel, ProjectGrant, ProjectGrantAspect, "GrantId"),
            input.grant_id.clone(),
        ) {
            Ok(g) => g,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        if let Err(cause) = reader.field(
            &grant,
            select_field::<_, _, _, bool, _, _>(SharedModel, ProjectGrant, ProjectGrantAspect, "GrantActive"),
        ) {
            return Err(HandlerFailure::Execution(cause));
        }
        match reader.mutation_target(&grant) {
            Ok(target) => Ok(target),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        _: &RevokeProjectInput,
        target: WorthQueryInvariantMutationTarget<SharedProjectSchema, ProjectGrant>,
        writer: &mut CandidateWriter<'_, SharedProjectSchema, RevokeProjectAccessBinding>,
    ) -> Result<u64, HandlerFailure<()>> {
        let entity = match writer.projected_entity(&target) {
            Ok(e) => e,
            Err(c) => return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(c))),
        };
        match writer.write_field(
            &entity,
            select_field::<_, _, _, bool, _, _>(SharedModel, ProjectGrant, ProjectGrantAspect, "GrantActive"),
            false,
        ) {
            Ok(()) => Ok(1),
            Err(c) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(c))),
        }
    }
}

impl WorthQueryApplicationContribution<SharedProjectSchema> for SharedProjectSurface {
    type Configuration = ();
    fn configure(
        (): (),
        setup: &mut WorthQueryApplicationContributionSetup<'_, SharedProjectSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        setup.handler::<WriteProjectVersionBinding, _>(WriteProjectHandler)?;
        setup.handler::<GrantProjectAccessBinding, _>(GrantProjectHandler)?;
        setup.handler::<RevokeProjectAccessBinding, _>(RevokeProjectHandler)?;
        setup.handler::<SetProjectAliasBinding, _>(SetProjectAliasHandler)?;
        Ok(())
    }
}

pub struct SharedProjectProgram;
pub struct SharedFeature;
pub struct WriteCompletion;
pub struct GrantCompletion;
pub struct RevokeCompletion;

impl ApplicationActionDelivery<SharedProjectSchema, WriteProjectVersionBinding> for WriteCompletion {
    type Mode = ApplicationSourceCompletion;
    const IDENTITY: &'static str = "worth.query.court.shared_access.write_completion.v1";
}
impl ApplicationActionDelivery<SharedProjectSchema, GrantProjectAccessBinding> for GrantCompletion {
    type Mode = ApplicationSourceCompletion;
    const IDENTITY: &'static str = "worth.query.court.shared_access.grant_completion.v1";
}
impl ApplicationActionDelivery<SharedProjectSchema, RevokeProjectAccessBinding> for RevokeCompletion {
    type Mode = ApplicationSourceCompletion;
    const IDENTITY: &'static str = "worth.query.court.shared_access.revoke_completion.v1";
}
impl ApplicationFeature<SharedProjectSchema> for SharedFeature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "worth.query.court.shared_access.feature.v1";
}
impl ApplicationProgramDefinition<SharedProjectSchema> for SharedProjectProgram {
    type Contributions = (SharedProjectSurface,);
    type Outputs = ApplicationProgramOutputs<ApplicationNoOutputGraph>;
    type Rules = ApplicationRuleLeaf;
    const IDENTITY: ApplicationProgramIdentity =
        ApplicationProgramIdentity::new("worth.query.court.shared_access.program.v1");
    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        vec![ApplicationFeatureSpec::root::<SharedProjectSchema, SharedFeature>()
            .action::<WriteProjectVersionBinding, WriteCompletion>()
            .finish_action()
            .action::<GrantProjectAccessBinding, GrantCompletion>()
            .finish_action()
            .action::<RevokeProjectAccessBinding, RevokeCompletion>()
            .finish_action()
            .action::<SetProjectAliasBinding, AliasCompletion>()
            .finish_action()
            .finish()]
    }
}
