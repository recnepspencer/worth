//! Immutable vault, grant and principals shared by the governed read courts.
use worth_query_decl::facade::{application_schema::fragment::select_field, authentication::*};
use worth_query_host::facade::{domain::WorthQueryInstalledApplicationSchema, primary_graph::*};

use super::retained_basis_cursor_disclosure_schema::*;

pub(super) fn seed_vault(
    graph: &mut WorthQueryPrimaryGraphBootstrap<HiddenSchema>,
    installed: &WorthQueryInstalledApplicationSchema<HiddenSchema>,
    reader_id: WorthQueryExternalPrincipalIdentity,
    admin_id: WorthQueryExternalPrincipalIdentity,
    initial_disclosure: u64,
    item_count: u64,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let pb = installed
        .principal_binding(HiddenPrincipal::reference())
        .unwrap();
    graph.bind_principal(
        &pb,
        WorthQueryApplicationPrincipalKey::new("reader-1").unwrap(),
        1_u64,
        reader_id,
        WorthQueryPrincipalMappingStatus::Enabled,
    )?;
    graph.bind_principal(
        &pb,
        WorthQueryApplicationPrincipalKey::new("admin-2").unwrap(),
        2_u64,
        admin_id,
        WorthQueryPrincipalMappingStatus::Enabled,
    )?;
    let vkey = || WorthQueryApplicationEntityKey::new("vault-v1".to_owned()).unwrap();
    let gkey = || WorthQueryApplicationEntityKey::new("grant-v1".to_owned()).unwrap();
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(Vault::reference(), vkey()).field(
            select_field::<_, _, _, String, _, _>(VaultFrag, Vault, VaultFacts, "VaultKey"),
            "v1".to_owned(),
        ),
    )?;
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(VaultGrant::reference(), gkey())
            .field(
                select_field::<_, _, _, String, _, _>(VaultFrag, VaultGrant, GrantFacts, "GId"),
                "g-v1".to_owned(),
            )
            .field(
                select_field::<_, _, _, u64, _, _>(VaultFrag, VaultGrant, GrantFacts, "GAct"),
                1_u64,
            )
            .field(
                select_field::<_, _, _, u64, _, _>(VaultFrag, VaultGrant, GrantFacts, "GPurp"),
                1_u64,
            )
            .field(
                select_field::<_, _, _, u64, _, _>(VaultFrag, VaultGrant, GrantFacts, "GStat"),
                1_u64,
            )
            .field(
                select_field::<_, _, _, String, _, _>(VaultFrag, VaultGrant, GrantFacts, "GScope"),
                "v1".to_owned(),
            )
            .field(
                select_field::<_, _, _, u64, _, _>(VaultFrag, VaultGrant, GrantFacts, "GNb"),
                0_u64,
            )
            .field(
                select_field::<_, _, _, u64, _, _>(VaultFrag, VaultGrant, GrantFacts, "GNa"),
                u64::MAX / 2,
            )
            .field(
                select_field::<_, _, _, u64, _, _>(VaultFrag, VaultGrant, GrantFacts, "GDepth"),
                0_u64,
            )
            .field(
                select_field::<_, _, _, u64, _, _>(VaultFrag, VaultGrant, GrantFacts, "GDisc"),
                initial_disclosure,
            ),
    )?;
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        GrGrantee::reference(),
        "grantee-v1".to_owned(),
        WorthQueryApplicationEntityKey::new("reader-1".to_owned()).unwrap(),
        gkey(),
    ))?;
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        GrGrantor::reference(),
        "grantor-v1".to_owned(),
        WorthQueryApplicationEntityKey::new("admin-2".to_owned()).unwrap(),
        gkey(),
    ))?;
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        GrResource::reference(),
        "resource-v1".to_owned(),
        gkey(),
        vkey(),
    ))?;
    for (idx, item_key) in (1_u64..=item_count).enumerate() {
        let rank = format!("CLASSIFIED-OMEGA-RANK-{:02}", 60 - idx * 10);
        let ikey = || WorthQueryApplicationEntityKey::new(format!("item-{item_key}")).unwrap();
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Item::reference(), ikey())
                .field(
                    select_field::<_, _, _, u64, _, _>(VaultFrag, Item, ItemFacts, "ItemKey"),
                    item_key,
                )
                .field(
                    select_field::<_, _, _, String, _, _>(VaultFrag, Item, ItemFacts, "Label"),
                    format!("Public {item_key}"),
                )
                .field(
                    select_field::<_, _, _, String, _, _>(VaultFrag, Item, ItemFacts, "SecretRank"),
                    rank,
                ),
        )?;
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            Holds::reference(),
            format!("holds-{item_key}"),
            vkey(),
            ikey(),
        ))?;
    }
    Ok(())
}
