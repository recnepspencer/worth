//! The installed principal shared by the checkpoint fixture's bootstrap callers.
use super::{external_identity, ConsumerPrincipalBinding, TopologySchemaBinding};
use crate::{BodyEditor, Principal};
use worth_query_decl::facade::application_schema::ApplicationRelationRef;
use worth_query_host::facade::{
    declaration::authentication::WorthQueryPrincipalMappingStatus,
    domain::WorthQueryInstalledApplicationSchema,
    primary_graph::{
        WorthQueryApplicationEntityKey, WorthQueryApplicationPrincipalKey,
        WorthQueryApplicationRelationSeed, WorthQueryPrimaryGraphBootstrap,
        WorthQueryPrimaryGraphInstallationDenial,
    },
};

pub(in crate::checkpoint_recovery) fn bind_model_owner<Schema: TopologySchemaBinding>(
    graph: &mut WorthQueryPrimaryGraphBootstrap<Schema>,
    installed: &WorthQueryInstalledApplicationSchema<Schema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    bind_model_principal(graph, installed, 1)
}

pub(super) fn bind_model_principal<Schema: TopologySchemaBinding>(
    graph: &mut WorthQueryPrimaryGraphBootstrap<Schema>,
    installed: &WorthQueryInstalledApplicationSchema<Schema>,
    identity: u64,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let principal = installed
        .principal_binding(ConsumerPrincipalBinding::reference::<Schema>())
        .expect("the principal mapping is installed");
    graph.bind_principal(
        &principal,
        WorthQueryApplicationPrincipalKey::new("model-owner").unwrap(),
        identity,
        external_identity(),
        WorthQueryPrincipalMappingStatus::Enabled,
    )
}

pub(in crate::checkpoint_recovery) fn link_body_editor<Schema: TopologySchemaBinding>(
    graph: &mut WorthQueryPrimaryGraphBootstrap<Schema>,
    key: &str,
) {
    link_model_owner(graph, key, BodyEditor::reference::<Schema>()).unwrap();
}

pub(in crate::checkpoint_recovery) fn link_model_owner<Schema, Scope, Relation>(
    graph: &mut WorthQueryPrimaryGraphBootstrap<Schema>,
    key: &str,
    relation: ApplicationRelationRef<Schema, Relation, Scope, Principal>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial>
where
    Schema: TopologySchemaBinding,
{
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        relation,
        format!("{key}-model-owner"),
        WorthQueryApplicationEntityKey::new(key).unwrap(),
        WorthQueryApplicationEntityKey::new("model-owner").unwrap(),
    ))
}
