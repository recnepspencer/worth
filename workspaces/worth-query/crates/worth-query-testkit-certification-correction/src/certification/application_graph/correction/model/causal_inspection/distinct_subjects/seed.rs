//! Authoritative bootstrap gives each observer an actual record and scoped grant.
use super::super::super::{adoption::*, schema::*};
use super::super::capability::Disclosure;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_host::facade::primary_graph::*;
pub(super) const OBSERVER: &str = "observer";
pub(super) const DECOY: &str = "observer-decoy";
pub(in super::super) fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<NumericSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    for key in [OBSERVER, DECOY] {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(
                Number::reference(),
                WorthQueryApplicationEntityKey::new(key).unwrap(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
                key.to_owned(),
            )
            .field(
                select_field::<_, _, _, Counter, _, _>(
                    NumericModel,
                    Number,
                    NumberFacts,
                    "Primary",
                ),
                Counter(17),
            )
            .field(
                select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Secondary"),
                0,
            )
            .field(
                select_field::<_, _, _, bool, _, _>(
                    NumericModel,
                    Number,
                    NumberFacts,
                    "ReadEnabled",
                ),
                true,
            )
            .field(
                select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Ceiling"),
                1000,
            )
            .field(
                select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Calculated"),
                0,
            ),
        )?;
        let grant_key = format!("{key}-inspection-grant");
        let grant =
            || WorthQueryApplicationEntityKey::<NumericSchema, Grant>::new(&grant_key).unwrap();
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Grant::reference(), grant())
                .field(select_field::<_, _, _, String, _, _>(NumericModel, crate::facade::certification::application_graph::correction::model::schema::storage_model::Grant, crate::facade::certification::application_graph::correction::model::schema::storage_model::GrantFacts, "GrantIdentity"), grant_key.clone())
                .field(select_field::<_, _, _, String, _, _>(NumericModel, crate::facade::certification::application_graph::correction::model::schema::storage_model::Grant, crate::facade::certification::application_graph::correction::model::schema::storage_model::GrantFacts, "GrantAction"), "inspect".to_owned())
                .field(select_field::<_, _, _, String, _, _>(NumericModel, crate::facade::certification::application_graph::correction::model::schema::storage_model::Grant, crate::facade::certification::application_graph::correction::model::schema::storage_model::GrantFacts, "GrantPurpose"), "audit".to_owned())
                .field(select_field::<_, _, _, String, _, _>(NumericModel, crate::facade::certification::application_graph::correction::model::schema::storage_model::Grant, crate::facade::certification::application_graph::correction::model::schema::storage_model::GrantFacts, "Disclosure"), "calculation".to_owned())
                .field(select_field::<_, _, _, String, _, _>(NumericModel, crate::facade::certification::application_graph::correction::model::schema::storage_model::Grant, crate::facade::certification::application_graph::correction::model::schema::storage_model::GrantFacts, "GrantStatus"), "active".to_owned())
                .field(select_field::<_, _, _, String, _, _>(NumericModel, crate::facade::certification::application_graph::correction::model::schema::storage_model::Grant, crate::facade::certification::application_graph::correction::model::schema::storage_model::GrantFacts, "GrantScopeKey"), key.to_owned())
                .field(select_field::<_, _, _, u64, _, _>(NumericModel, crate::facade::certification::application_graph::correction::model::schema::storage_model::Grant, crate::facade::certification::application_graph::correction::model::schema::storage_model::GrantFacts, "GrantNotBefore"), 0)
                .field(select_field::<_, _, _, u64, _, _>(NumericModel, crate::facade::certification::application_graph::correction::model::schema::storage_model::Grant, crate::facade::certification::application_graph::correction::model::schema::storage_model::GrantFacts, "GrantNotAfter"), u64::MAX)
                .field(select_field::<_, _, _, u64, _, _>(NumericModel, crate::facade::certification::application_graph::correction::model::schema::storage_model::Grant, crate::facade::certification::application_graph::correction::model::schema::storage_model::GrantFacts, "GrantDepth"), 0),
        )?;
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            GrantResource::reference(),
            format!("{key}-resource"),
            grant(),
            WorthQueryApplicationEntityKey::<NumericSchema, Number>::new(key).unwrap(),
        ))?;
        let principal = || {
            WorthQueryApplicationEntityKey::<NumericSchema, Principal>::new("numeric-operator")
                .unwrap()
        };
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            GrantGrantor::reference(),
            format!("{key}-grantor"),
            principal(),
            grant(),
        ))?;
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            GrantGrantee::reference(),
            format!("{key}-grantee"),
            principal(),
            grant(),
        ))?;
    }
    Ok(())
}
