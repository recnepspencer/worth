//! One literal active capability and independent READ grant on the actual root.
use super::{super::schema::*, access::grants::*};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_host::facade::primary_graph::*;
pub(in super::super) fn populate(
    graph: &mut WorthQueryPrimaryGraphBootstrap<Catalog>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(
            BoxGrant::reference(),
            WorthQueryApplicationEntityKey::new("watch-access").unwrap(),
        )
        .field(
            select_field::<_, _, _, String, _, _>(
                BoxGrantRecords,
                BoxGrant,
                BoxGrantFacts,
                "GrantIdentity",
            ),
            "watch-access".to_owned(),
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
            "catalog".to_owned(),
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
        "watch-grant-resource",
        WorthQueryApplicationEntityKey::new("watch-access").unwrap(),
        WorthQueryApplicationEntityKey::new("catalog").unwrap(),
    ))?;
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        GrantGrantee::reference(),
        "watch-grant-grantee",
        WorthQueryApplicationEntityKey::new("catalog-reader").unwrap(),
        WorthQueryApplicationEntityKey::new("watch-access").unwrap(),
    ))?;
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        GrantGrantor::reference(),
        "watch-grant-grantor",
        WorthQueryApplicationEntityKey::new("catalog-reader").unwrap(),
        WorthQueryApplicationEntityKey::new("watch-access").unwrap(),
    ))?;
    Ok(())
}
