//! Bootstrap the real adoption grant and its principal/resource edges.
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationEntityKey, WorthQueryApplicationEntitySeed,
    WorthQueryApplicationRelationSeed, WorthQueryPrimaryGraphBootstrap,
};
pub fn seed(graph: &mut WorthQueryPrimaryGraphBootstrap<NumericSchema>) {
    graph
        .bind_entity(
            WorthQueryApplicationEntitySeed::new(Grant::reference(), key("adoption-grant"))
                .field(
                    select_field::<_, _, _, String, _, _>(NumericModel, crate::facade::certification::application_graph::correction::model::schema::storage_model::Grant, crate::facade::certification::application_graph::correction::model::schema::storage_model::GrantFacts, "GrantIdentity"),
                    "adoption-grant".to_owned(),
                )
                .field(select_field::<_, _, _, String, _, _>(NumericModel, crate::facade::certification::application_graph::correction::model::schema::storage_model::Grant, crate::facade::certification::application_graph::correction::model::schema::storage_model::GrantFacts, "GrantAction"), "adopt-program".to_owned())
                .field(
                    select_field::<_, _, _, String, _, _>(NumericModel, crate::facade::certification::application_graph::correction::model::schema::storage_model::Grant, crate::facade::certification::application_graph::correction::model::schema::storage_model::GrantFacts, "GrantPurpose"),
                    "numeric-administration".to_owned(),
                )
                .field(
                    select_field::<_, _, _, String, _, _>(NumericModel, crate::facade::certification::application_graph::correction::model::schema::storage_model::Grant, crate::facade::certification::application_graph::correction::model::schema::storage_model::GrantFacts, "Disclosure"),
                    "numeric-administration".to_owned(),
                )
                .field(select_field::<_, _, _, String, _, _>(NumericModel, crate::facade::certification::application_graph::correction::model::schema::storage_model::Grant, crate::facade::certification::application_graph::correction::model::schema::storage_model::GrantFacts, "GrantStatus"), "active".to_owned())
                .field(select_field::<_, _, _, String, _, _>(NumericModel, crate::facade::certification::application_graph::correction::model::schema::storage_model::Grant, crate::facade::certification::application_graph::correction::model::schema::storage_model::GrantFacts, "GrantScopeKey"), "numeric".to_owned())
                .field(select_field::<_, _, _, u64, _, _>(NumericModel, crate::facade::certification::application_graph::correction::model::schema::storage_model::Grant, crate::facade::certification::application_graph::correction::model::schema::storage_model::GrantFacts, "GrantNotBefore"), 0_u64)
                .field(select_field::<_, _, _, u64, _, _>(NumericModel, crate::facade::certification::application_graph::correction::model::schema::storage_model::Grant, crate::facade::certification::application_graph::correction::model::schema::storage_model::GrantFacts, "GrantNotAfter"), u64::MAX)
                .field(select_field::<_, _, _, u64, _, _>(NumericModel, crate::facade::certification::application_graph::correction::model::schema::storage_model::Grant, crate::facade::certification::application_graph::correction::model::schema::storage_model::GrantFacts, "GrantDepth"), 0_u64),
        )
        .unwrap();
    graph
        .bind_relation(WorthQueryApplicationRelationSeed::new(
            GrantResource::reference(),
            "adoption-resource",
            key::<Grant>("adoption-grant"),
            key::<Number>("numeric"),
        ))
        .unwrap();
    graph
        .bind_relation(WorthQueryApplicationRelationSeed::new(
            GrantGrantor::reference(),
            "adoption-grantor",
            key::<Principal>("numeric-operator"),
            key::<Grant>("adoption-grant"),
        ))
        .unwrap();
    graph
        .bind_relation(WorthQueryApplicationRelationSeed::new(
            GrantGrantee::reference(),
            "adoption-grantee",
            key::<Principal>("numeric-operator"),
            key::<Grant>("adoption-grant"),
        ))
        .unwrap();
}
pub fn key<E>(name: &str) -> WorthQueryApplicationEntityKey<NumericSchema, E> {
    WorthQueryApplicationEntityKey::new(name).unwrap()
}
