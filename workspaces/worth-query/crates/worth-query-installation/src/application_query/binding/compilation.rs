use crate::application_query::denial::{canonical_work_denial, graph_obligation_denial};
use worth_query_declaration::facade::{
    application_query::{
        ApplicationQueryAuthorizationRequirement, ErasedApplicationQueryDefinition,
    },
    application_schema::ApplicationSchema,
};

use crate::{
    application_query::{
        authority_seal::derive_installed_query_authority_seal,
        canonical_basis::prepare_installed_query_basis,
        WorthQueryApplicationQueryInstallationDenial,
        WorthQueryApplicationQueryInstallationDenialKind,
        WorthQueryInstalledApplicationContinuationContract,
        WorthQueryInstalledApplicationLiveContract,
        WorthQueryInstalledApplicationQueryAuthorization,
        WorthQueryInstalledApplicationQueryIdentity,
        WorthQueryInstalledApplicationReadFamilyBinding, WorthQueryInstalledGraphReadContract,
    },
    application_schema::WorthQueryInstalledApplicationSchema,
    authority_cryptography::AuthoritySealVerification,
    canonical_work::WorthQueryCanonicalWorkEvidence,
    graph_obligation::{bind_query_obligations, install_disclosure_capabilities},
};

use super::WorthQueryCompiledApplicationQuery;

impl WorthQueryCompiledApplicationQuery {
    pub(crate) fn compile<Schema>(
        schema: &WorthQueryInstalledApplicationSchema<Schema>,
        definition: &ErasedApplicationQueryDefinition,
    ) -> Result<Self, WorthQueryApplicationQueryInstallationDenial>
    where
        Schema: ApplicationSchema,
    {
        let canonical_work_policy =
            crate::application_query::WorthQueryApplicationQueryCanonicalWorkPolicy::for_definition(
                definition,
                schema.identity_budget,
            );
        let read_graph = WorthQueryInstalledGraphReadContract::compile(
            definition,
            schema.binding_identity().schema_identity(),
            canonical_work_policy.installation(),
        )
        .map_err(|denial| canonical_work_denial(definition.name(), denial))?;
        let binding_identity = schema.binding_identity();
        let canonical = prepare_installed_query_basis(
            binding_identity.package_identity(),
            binding_identity.schema_identity(),
            definition,
            &read_graph,
            canonical_work_policy.installation(),
        )
        .map_err(|denial| canonical_work_denial(definition.name(), denial))?;
        let identity = WorthQueryInstalledApplicationQueryIdentity::from_canonical(&canonical);
        let continuation = WorthQueryInstalledApplicationContinuationContract::compile(
            definition,
            &read_graph,
            canonical_work_policy.installation(),
        )
        .map_err(|denial| canonical_work_denial(definition.name(), denial))?;
        let live = WorthQueryInstalledApplicationLiveContract::compile(
            definition,
            schema.installed_declaration(),
            &read_graph,
            continuation.as_ref(),
        )?;
        let authorization = install_authorization(schema, definition)?;
        let disclosure_capabilities =
            install_disclosure_capabilities(schema, definition.disclosure());
        let obligations = bind_query_obligations(
            schema.identity_budget,
            &binding_identity,
            definition.name(),
            &identity,
            &read_graph,
            &authorization,
            &disclosure_capabilities,
        )
        .map_err(|denial| graph_obligation_denial(definition.name(), denial))?;
        let installation_canonical_work = schema.installation_canonical_work().combine(
            read_graph
                .canonical_basis()
                .work()
                .combine(read_graph.canonical_planning_basis().work())
                .combine(canonical.work())
                .combine(
                    continuation
                        .as_ref()
                        .map_or(WorthQueryCanonicalWorkEvidence::zero(), |contract| {
                            contract.canonical_basis().work()
                        }),
                )
                .combine(obligations.installation_evidence().canonical_work()),
        );
        let expression_context_schema = (definition.cardinality() == worth_query_declaration::facade::application_query::ApplicationQueryCardinality::ExactlyOne)
            .then(|| definition.result_shape().expression_context_schema(schema.installed_declaration().members()).ok())
            .flatten();
        let read_family = WorthQueryInstalledApplicationReadFamilyBinding::bind(read_graph);
        let authority_identity = derive_installed_query_authority_seal(
            &schema.package_authority.authority_key,
            &binding_identity,
            &identity,
            obligations.identity(),
        );
        Ok(Self {
            expression_context_schema,
            binding_identity,
            canonical,
            canonical_work_policy,
            installation_canonical_work,
            identity,
            authority_identity,
            authority_verification: AuthoritySealVerification::sealed_under(
                &schema.package_authority.authority_key,
            ),
            definition: definition.clone(),
            shared_name: std::sync::Arc::new(definition.name().to_owned()),
            parameter_type: definition.parameter_identity(),
            result_type: definition.result_identity(),
            read_family,
            continuation,
            live,
            authorization,
            obligations,
        })
    }
}

fn install_authorization<Schema>(
    schema: &WorthQueryInstalledApplicationSchema<Schema>,
    definition: &ErasedApplicationQueryDefinition,
) -> Result<
    WorthQueryInstalledApplicationQueryAuthorization,
    WorthQueryApplicationQueryInstallationDenial,
>
where
    Schema: ApplicationSchema,
{
    match definition.authorization() {
        ApplicationQueryAuthorizationRequirement::Public => {
            Ok(WorthQueryInstalledApplicationQueryAuthorization::Public)
        }
        ApplicationQueryAuthorizationRequirement::Ability {
            ability,
            scope_entity,
        }
        | ApplicationQueryAuthorizationRequirement::RowAbility {
            ability,
            scope_entity,
        } => schema
            .installed_ability_requirement(ability, scope_entity)
            .cloned()
            .map(|requirement| match definition.authorization() {
                ApplicationQueryAuthorizationRequirement::RowAbility { .. } => {
                    WorthQueryInstalledApplicationQueryAuthorization::RowAbility(requirement)
                }
                _ => WorthQueryInstalledApplicationQueryAuthorization::Ability(requirement),
            })
            .ok_or_else(|| {
                WorthQueryApplicationQueryInstallationDenial::new(
                    WorthQueryApplicationQueryInstallationDenialKind::AuthorizationNotInstalled,
                    definition.name(),
                )
            }),
    }
}
