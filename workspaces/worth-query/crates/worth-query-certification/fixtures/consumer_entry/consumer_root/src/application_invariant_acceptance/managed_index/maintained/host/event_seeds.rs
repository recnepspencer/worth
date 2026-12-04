//! Explicit initialization of authored ordered-event memberships.
use super::super::events::{composition, prefix::PrefixIndex, rule, schema::*};
use super::{catalog_authorization, prefix_observation, EventHost, EVENT_GROWTH_POLICY};
use crate::application_invariant_acceptance::{authentication, resources};
use std::sync::Arc;
use worth_query_decl::facade::application_program::*;
use worth_query_decl::facade::application_schema::{
    fragment::select_field, ApplicationSchema as _,
};
use worth_query_host::facade::{application_installation::*, primary_graph::*};

pub(in super::super) fn install_events_seeded(
    records: Arc<rule::Calls>,
    directories: &[&str],
    items: impl IntoIterator<Item = (&'static str, String)>,
    predecessor: Option<(&str, &str)>,
) -> EventHost {
    let declaration = Catalog::declaration().unwrap();
    let program = ApplicationProgramAuthoring::<Catalog, composition::Program>::begin()
        .with_schema(&declaration)
        .validated_program()
        .unwrap();
    in_memory_program(
        program,
        declaration,
        (composition::Configuration {
            provider: Arc::new(prefix_observation::Calls::default()),
            records,
        },),
        ApplicationBuildIdentity::parse("19191919-1919-4919-8919-191919191930").unwrap(),
        resources::application_limits_with_observations(EVENT_GROWTH_POLICY, 320),
        |phase, graph, installed| {
            graph.initialize_managed_index::<PrefixIndex>(phase)?;
            graph.bind_principal(
                &installed.principal_binding(CatalogPrincipal::reference()).unwrap(),
                WorthQueryApplicationPrincipalKey::new("seeded-event-reader").unwrap(),
                1u64,
                authentication::external_identity(),
                worth_query_host::facade::declaration::authentication::WorthQueryPrincipalMappingStatus::Enabled,
            )?;
            for &name in directories {
                graph.bind_entity(
                    WorthQueryApplicationEntitySeed::new(Directory::reference(), key(name))
                        .field(select_field::<_, _, _, String, _, _>(CatalogRecords, Directory, DirectoryFacts, "DirectoryIdentity"), name.to_owned()),
                )?;
                catalog_authorization::seed_editor(graph, Directory::editor(), name, "seeded-event-reader")?;
            }
            for (directory, item) in items {
                graph.bind_entity(
                    WorthQueryApplicationEntitySeed::new(Item::reference(), key(&item))
                        .field(select_item_identity(), item.clone())
                        .field(select_item_name(), format!("match-{item}").into())
                        .field(select_item_enabled(), true),
                )?;
                graph.bind_relation(WorthQueryApplicationRelationSeed::new(
                    Contains::reference(), format!("{directory}-{item}"), key(directory), key(&item),
                ))?;
            }
            if let Some((event, previous)) = predecessor {
                graph.bind_relation(WorthQueryApplicationRelationSeed::new(
                    Previous::reference(), format!("{event}-previous"), key(event), key(previous),
                ))?;
            }
            Ok(())
        },
    ).unwrap()
}

fn key<Entity>(name: &str) -> WorthQueryApplicationEntityKey<Catalog, Entity> {
    WorthQueryApplicationEntityKey::new(name).unwrap()
}
