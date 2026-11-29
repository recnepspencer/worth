//! Fresh authentic application worlds and credentials, separate from the reference.
use super::{application::*, control::Control};
use crate::principal::*;
use worth_query_decl::facade::application_program::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_host::facade::application_installation::{
    ApplicationBuildIdentity, WorthQueryApplicationLimits,
};
use worth_query_host::facade::{
    admission::authenticated_principal as authentication,
    application_installation,
    declaration::authentication::{
        WorthQueryExternalPrincipalIdentity, WorthQueryPrincipalMappingStatus,
    },
    primary_graph::*,
};
pub(super) type Application =
    application_installation::WorthQueryProgramApplicationRuntime<Schema, Program>;
pub(super) fn install_with_limits(
    control: std::sync::Arc<Control>,
    limits: WorthQueryApplicationLimits,
) -> Application {
    let world = &control.world;
    let program = ApplicationProgramAuthoring::<Schema, Program>::begin()
        .validated_program()
        .unwrap();
    let declaration =
        <Schema as worth_query_decl::facade::application_schema::ApplicationSchema>::declaration()
            .unwrap();
    application_installation::in_memory_program(
        program,
        declaration,
        (control.clone(),),
        ApplicationBuildIdentity::parse("11111111-1111-1111-1111-111111111111").unwrap(),
        limits,
        |_phase, graph, installed| {
            let principal = installed
                .principal_binding(ConsumerPrincipalBinding::reference::<Schema>())
                .unwrap();
            graph.bind_principal(
                &principal,
                WorthQueryApplicationPrincipalKey::new("model-owner").unwrap(),
                1,
                external_identity(),
                WorthQueryPrincipalMappingStatus::Enabled,
            )?;
            for key in world.members.iter().map(|member| member.key).chain([100]) {
                let key_name = format!("member-{key}");
                graph.bind_entity(
                    WorthQueryApplicationEntitySeed::new(
                        Node::reference::<Schema>(),
                        WorthQueryApplicationEntityKey::new(key_name.clone()).unwrap(),
                    )
                    .field(
                        select_field::<_, _, _, String, _, _>(
                            HistoryRecords,
                            Node,
                            NodeFacts,
                            "NodeKey",
                        ),
                        format!("member-{:03}", key),
                    )
                    .field(
                        select_field::<_, _, _, u64, _, _>(
                            HistoryRecords,
                            Node,
                            NodeFacts,
                            "Revision",
                        ),
                        0,
                    )
                    .field(
                        select_field::<_, _, _, u64, _, _>(
                            HistoryRecords,
                            Node,
                            NodeFacts,
                            "Value",
                        ),
                        0,
                    )
                    .field(
                        select_field::<_, _, _, u64, _, _>(
                            HistoryRecords,
                            Node,
                            NodeFacts,
                            "Applied",
                        ),
                        0,
                    ),
                )?;
                crate::checkpoint_recovery::support::principal_bootstrap::link_model_owner(
                    graph,
                    &key_name,
                    Node::owner::<Schema>(),
                )?;
            }
            for (child, parents) in world
                .members
                .iter()
                .map(|member| (member.key, &member.upstream))
                .chain(std::iter::once((100, &world.requested)))
            {
                for parent in parents {
                    let parent = world.members[*parent].key;
                    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
                        Prerequisite::reference::<Schema>(),
                        format!("member-{child}-requires-{parent}"),
                        WorthQueryApplicationEntityKey::new(format!("member-{child}")).unwrap(),
                        WorthQueryApplicationEntityKey::new(format!("member-{parent}")).unwrap(),
                    ))?;
                }
            }
            Ok(())
        },
    )
    .unwrap()
}
fn external_identity() -> WorthQueryExternalPrincipalIdentity {
    crate::checkpoint_recovery::support::authentication_fixture::FixtureAuthenticationRealm::NeutralHistory
        .external_identity()
}

pub(super) fn authenticate<Program>(
    application: &application_installation::WorthQueryProgramApplicationRuntime<Schema, Program>,
) -> (
    authentication::WorthQueryRequestScope,
    authentication::WorthQueryAuthenticatedExternalPrincipal<Schema>,
)
where
    Program: ApplicationProgramDefinition<Schema>,
{
    use crate::checkpoint_recovery::support::authentication_fixture::{
        authenticate_in_realm, FixtureAuthenticationRealm,
    };
    authenticate_in_realm(
        application,
        FixtureAuthenticationRealm::NeutralHistory,
        authentication::WorthQueryAdmissionClock::system(),
    )
}
