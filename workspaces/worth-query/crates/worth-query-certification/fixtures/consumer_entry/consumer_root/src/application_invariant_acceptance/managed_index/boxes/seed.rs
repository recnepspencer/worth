//! Literal authored boxes and an actual scoped active grant.
use super::super::schema::*;
use super::{access::grants::*, coordinates::Coordinates, field::ItemBounds};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_host::facade::primary_graph::*;
pub const BOXES: [(&str, Coordinates, bool); 6] = [
    ("box-a", Coordinates::new(0, 0, 2, 2), true),
    ("box-b", Coordinates::new(2, 2, 4, 4), true),
    ("box-c", Coordinates::new(0, 0, 2, 2), true),
    ("box-d", Coordinates::new(-4, -3, -2, -1), true),
    ("box-e", Coordinates::new(1, 1, 3, 3), false),
    ("box-f", Coordinates::new(8, 8, 8, 8), true),
];
pub fn populate(
    graph: &mut WorthQueryPrimaryGraphBootstrap<Catalog>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    for (identity, bounds, enabled) in BOXES {
        seed_box(graph, "boxes", identity, bounds, enabled)?;
    }
    seed_box(
        graph,
        "invalid-boxes",
        "invalid-box",
        Coordinates::new(2, 0, 1, 1),
        true,
    )?;
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(
            BoxGrant::reference(),
            WorthQueryApplicationEntityKey::new("box-access").unwrap(),
        )
        .field(
            select_field::<_, _, _, String, _, _>(
                BoxGrantRecords,
                BoxGrant,
                BoxGrantFacts,
                "GrantIdentity",
            ),
            "box-access".to_owned(),
        )
        .field(
            select_field::<_, _, _, u64, _, _>(
                BoxGrantRecords,
                BoxGrant,
                BoxGrantFacts,
                "GrantAction",
            ),
            1u64,
        )
        .field(
            select_field::<_, _, _, u64, _, _>(
                BoxGrantRecords,
                BoxGrant,
                BoxGrantFacts,
                "GrantPurpose",
            ),
            1u64,
        )
        .field(
            select_field::<_, _, _, u64, _, _>(
                BoxGrantRecords,
                BoxGrant,
                BoxGrantFacts,
                "GrantStatus",
            ),
            1u64,
        )
        .field(
            select_field::<_, _, _, u64, _, _>(
                BoxGrantRecords,
                BoxGrant,
                BoxGrantFacts,
                "GrantReadStatus",
            ),
            1u64,
        )
        .field(
            select_field::<_, _, _, String, _, _>(
                BoxGrantRecords,
                BoxGrant,
                BoxGrantFacts,
                "GrantScope",
            ),
            "boxes".to_owned(),
        )
        .field(
            select_field::<_, _, _, u64, _, _>(
                BoxGrantRecords,
                BoxGrant,
                BoxGrantFacts,
                "GrantNotBefore",
            ),
            0u64,
        )
        .field(
            select_field::<_, _, _, u64, _, _>(
                BoxGrantRecords,
                BoxGrant,
                BoxGrantFacts,
                "GrantNotAfter",
            ),
            u64::MAX,
        )
        .field(
            select_field::<_, _, _, u64, _, _>(
                BoxGrantRecords,
                BoxGrant,
                BoxGrantFacts,
                "GrantDepth",
            ),
            0u64,
        )
        .field(
            select_field::<_, _, _, u64, _, _>(
                BoxGrantRecords,
                BoxGrant,
                BoxGrantFacts,
                "GrantDisclosure",
            ),
            1u64,
        ),
    )?;
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        GrantResource::reference(),
        "box-grant-resource",
        WorthQueryApplicationEntityKey::new("box-access").unwrap(),
        WorthQueryApplicationEntityKey::new("boxes").unwrap(),
    ))?;
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        GrantGrantee::reference(),
        "box-grant-grantee",
        WorthQueryApplicationEntityKey::new("catalog-reader").unwrap(),
        WorthQueryApplicationEntityKey::new("box-access").unwrap(),
    ))?;
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        GrantGrantor::reference(),
        "box-grant-grantor",
        WorthQueryApplicationEntityKey::new("catalog-reader").unwrap(),
        WorthQueryApplicationEntityKey::new("box-access").unwrap(),
    ))?;
    Ok(())
}
fn seed_box(
    graph: &mut WorthQueryPrimaryGraphBootstrap<Catalog>,
    directory: &str,
    identity: &str,
    bounds: Coordinates,
    enabled: bool,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let key = WorthQueryApplicationEntityKey::new(identity).unwrap();
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(
            Item::reference(),
            WorthQueryApplicationEntityKey::new(identity).unwrap(),
        )
        .field(
            select_field::<_, _, _, String, _, _>(CatalogRecords, Item, ItemFacts, "ItemIdentity"),
            identity.to_owned(),
        )
        .field(
            select_field::<_, _, _, <ItemName as RecordSelection>::Value, _, _>(
                CatalogRecords,
                Item,
                ItemFacts,
                "ItemName",
            ),
            identity.to_owned().into(),
        )
        .field(
            select_field::<_, _, _, bool, _, _>(CatalogRecords, Item, ItemFacts, "ItemEnabled"),
            enabled,
        )
        .field(
            select_field::<_, _, _, <ItemBounds as RecordSelection>::Value, _, _>(
                CatalogRecords,
                Item,
                ItemFacts,
                "ItemBounds",
            ),
            bounds,
        ),
    )?;
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        Contains::reference(),
        format!("contains-{identity}"),
        WorthQueryApplicationEntityKey::new(directory).unwrap(),
        key,
    ))
}
