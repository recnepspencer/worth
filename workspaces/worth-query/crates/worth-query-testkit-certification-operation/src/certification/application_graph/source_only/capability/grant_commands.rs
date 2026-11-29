//! Existing keyed revocation owns admission, projection, and the actual status transition.
pub use super::{grants::*, host::Host, schema::*};
use worth_query_decl::facade::application_schema::fragment::select_field;
pub use worth_query_host::facade::runtime::ExecutionAllocationPolicy::SystemAllocation;
pub use worth_query_host::facade::{
    admission::authenticated_principal::*, application_entry::*,
    declaration::application_schema::*, primary_graph::*,
};
pub fn revoke<'a>(
    host: &'a Host,
    principal: &WorthQueryAuthenticatedExternalPrincipal<CapabilitySchema>,
    scope: &WorthQueryRequestScope,
    key: u64,
) -> WorthQueryCapabilityCommandAdvance<
    WorthQueryCapabilityCommand<
        'a,
        CapabilitySchema,
        super::program::Program,
        WorthQueryApplicationCapabilityRevocationDenial<String>,
    >,
    WorthQueryCompletedCapabilityCommand<
        'a,
        CapabilitySchema,
        super::program::Program,
        WorthQueryApplicationCapabilityRevocationDenial<String>,
    >,
    WorthQueryTerminalCapabilityCommand<
        'a,
        CapabilitySchema,
        super::program::Program,
        WorthQueryApplicationCapabilityRevocationDenial<String>,
    >,
    WorthQueryApplicationCapabilityRevocationDenial<String>,
> {
    let request = host.application.runtime().request(principal, scope);
    let mut command = retain_revocation(host, principal, scope, key);
    loop {
        match command.advance(&request) {
            WorthQueryCapabilityCommandAdvance::Progress(retained) => command = retained,
            completed_or_refused => return completed_or_refused,
        }
    }
}

pub type Revocation<'a> = WorthQueryCapabilityCommand<
    'a,
    CapabilitySchema,
    super::program::Program,
    WorthQueryApplicationCapabilityRevocationDenial<String>,
>;

pub fn retain_revocation<'a>(
    host: &'a Host,
    principal: &WorthQueryAuthenticatedExternalPrincipal<CapabilitySchema>,
    scope: &WorthQueryRequestScope,
    key: u64,
) -> Revocation<'a> {
    let input = RevokeInput {
        identity: DOCUMENT_IDENTITY.to_owned(),
        grant: "source-child".to_owned(),
    };
    let request = host.application.runtime().request(principal, scope);
    request
        .retain_capability_revocation_in_program(
            &host.application,
            DocumentPrincipalBinding::reference(),
            RevocationCapability::reference(),
            RevokeGrant::reference(),
            input,
            key,
            TypedMutationPreconditions::default(),
            move |phase, admission| {
                let projected = host
                    .projection
                    .project_admitted_operation(
                        phase,
                        &admission,
                        |reader, document| -> Result<(), String> {
                            let grant = reader
                                .resolve_entity(
                                    select_field::<_, _, _, String, _, _>(
                                        CapabilityModel,
                                        Grant,
                                        GrantFacts,
                                        "GrantIdentity",
                                    ),
                                    "source-child".to_owned(),
                                )
                                .map_err(|cause| format!("{cause:?}"))?;
                            reader
                                .require_decision_relation(
                                    GrantResource::reference(),
                                    &grant,
                                    document,
                                )
                                .map_err(|cause| format!("{cause:?}"))?;
                            let status = reader
                                .decision_field(
                                    &grant,
                                    select_field::<_, _, _, u64, _, _>(
                                        CapabilityModel,
                                        Grant,
                                        GrantFacts,
                                        "GrantStatus",
                                    ),
                                )
                                .map_err(|cause| format!("{cause:?}"))?;
                            if status != Some(1) {
                                return Err("target grant is not active".into());
                            };
                            Ok(())
                        },
                        SystemAllocation,
                    )
                    .map_err(|cause| format!("{cause:?}"))?;
                let (result, projection, _) = projected.into_parts();
                result?;
                let reads = host
                    .application
                    .runtime()
                    .begin_projected_application_read_attempt(
                        phase,
                        admission,
                        projection,
                        SystemAllocation,
                    )
                    .map_err(|cause| format!("{cause:?}"))?;
                let grant = reads
                    .resolve_entity(
                        phase,
                        select_field::<_, _, _, String, _, _>(
                            CapabilityModel,
                            Grant,
                            GrantFacts,
                            "GrantIdentity",
                        ),
                        "source-child".to_owned(),
                    )
                    .map_err(|cause| format!("{cause:?}"))?;
                reads
                    .complete_projected_dependencies(phase, SystemAllocation)
                    .map_err(|cause| format!("{cause:?}"))?
                    .materialize_capability_revocation_program(&grant)
                    .map_err(|cause| format!("{cause:?}"))
            },
        )
        .unwrap_or_else(|(_, _, _, denial)| panic!("fixture command capture: {denial:?}"))
}
