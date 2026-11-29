//! Production bootstrap issuance of exact, explicitly supplied deployment grants.
use super::*;
use crate::BankProgramDeploymentGrantSeed;
use bank_domain::schema::{
    DeploymentRecords, ProgramDeploymentGrant, ProgramDeploymentGrantFacts, ProgramDeploymentScope,
    ProgramDeploymentScopeFacts,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_host::facade::declaration::application_program::ApplicationProgramRevision;
pub(crate) fn bind_program_deployment_scopes(
    graph: &mut WorthQueryPrimaryGraphBootstrap<BankSchema>,
    revisions: &[ApplicationProgramRevision],
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    for revision in revisions {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(
                ProgramDeploymentScope::reference(),
                entity_key(scope_key(revision)),
            )
            .field(
                select_field::<
                    _,
                    _,
                    _,
                    <ProgramDeploymentSourceRevision as RecordSelection>::Value,
                    _,
                    _,
                >(
                    DeploymentRecords,
                    ProgramDeploymentScope,
                    ProgramDeploymentScopeFacts,
                    "ProgramDeploymentSourceRevision",
                ),
                revision.to_string(),
            ),
        )?;
    }
    Ok(())
}
pub(crate) fn bind_program_deployment_grants(
    graph: &mut WorthQueryPrimaryGraphBootstrap<BankSchema>,
    grants: &[BankProgramDeploymentGrantSeed],
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    for grant in grants {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(
                ProgramDeploymentGrant::reference(),
                entity_key(grant.key.as_str().to_owned()),
            )
            .field(
                select_field::<
                    _,
                    _,
                    _,
                    <ProgramDeploymentGrantIdentity as RecordSelection>::Value,
                    _,
                    _,
                >(
                    DeploymentRecords,
                    ProgramDeploymentGrant,
                    ProgramDeploymentGrantFacts,
                    "ProgramDeploymentGrantIdentity",
                ),
                grant.key.as_str().to_owned(),
            )
            .field(
                select_field::<
                    _,
                    _,
                    _,
                    <ProgramDeploymentGrantSourceRevision as RecordSelection>::Value,
                    _,
                    _,
                >(
                    DeploymentRecords,
                    ProgramDeploymentGrant,
                    ProgramDeploymentGrantFacts,
                    "ProgramDeploymentGrantSourceRevision",
                ),
                grant.source.to_string(),
            )
            .field(
                select_field::<
                    _,
                    _,
                    _,
                    <ProgramDeploymentGrantAction as RecordSelection>::Value,
                    _,
                    _,
                >(
                    DeploymentRecords,
                    ProgramDeploymentGrant,
                    ProgramDeploymentGrantFacts,
                    "ProgramDeploymentGrantAction",
                ),
                "deploy-bank-program".to_owned(),
            )
            .field(
                select_field::<
                    _,
                    _,
                    _,
                    <ProgramDeploymentGrantPurpose as RecordSelection>::Value,
                    _,
                    _,
                >(
                    DeploymentRecords,
                    ProgramDeploymentGrant,
                    ProgramDeploymentGrantFacts,
                    "ProgramDeploymentGrantPurpose",
                ),
                "program-deployment".to_owned(),
            )
            .field(
                select_field::<
                    _,
                    _,
                    _,
                    <ProgramDeploymentGrantStatus as RecordSelection>::Value,
                    _,
                    _,
                >(
                    DeploymentRecords,
                    ProgramDeploymentGrant,
                    ProgramDeploymentGrantFacts,
                    "ProgramDeploymentGrantStatus",
                ),
                "active".to_owned(),
            )
            .field(
                select_field::<
                    _,
                    _,
                    _,
                    <ProgramDeploymentGrantNotBefore as RecordSelection>::Value,
                    _,
                    _,
                >(
                    DeploymentRecords,
                    ProgramDeploymentGrant,
                    ProgramDeploymentGrantFacts,
                    "ProgramDeploymentGrantNotBefore",
                ),
                grant.not_before,
            )
            .field(
                select_field::<
                    _,
                    _,
                    _,
                    <ProgramDeploymentGrantNotAfter as RecordSelection>::Value,
                    _,
                    _,
                >(
                    DeploymentRecords,
                    ProgramDeploymentGrant,
                    ProgramDeploymentGrantFacts,
                    "ProgramDeploymentGrantNotAfter",
                ),
                grant.not_after,
            )
            .field(
                select_field::<
                    _,
                    _,
                    _,
                    <ProgramDeploymentGrantDepth as RecordSelection>::Value,
                    _,
                    _,
                >(
                    DeploymentRecords,
                    ProgramDeploymentGrant,
                    ProgramDeploymentGrantFacts,
                    "ProgramDeploymentGrantDepth",
                ),
                0,
            ),
        )?;
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            ProgramDeploymentGrantResource::reference(),
            format!("{}:resource", grant.key.as_str()),
            entity_key(grant.key.as_str().to_owned()),
            entity_key(scope_key(&grant.source)),
        ))?;
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            ProgramDeploymentGrantGrantor::reference(),
            format!("{}:grantor", grant.key.as_str()),
            entity_key(principal_key(grant.grantor.get())),
            entity_key(grant.key.as_str().to_owned()),
        ))?;
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            ProgramDeploymentGrantGrantee::reference(),
            format!("{}:grantee", grant.key.as_str()),
            entity_key(principal_key(grant.grantee.get())),
            entity_key(grant.key.as_str().to_owned()),
        ))?;
    }
    Ok(())
}
fn scope_key(revision: &ApplicationProgramRevision) -> String {
    format!("bank-program-deployment:{revision}")
}
