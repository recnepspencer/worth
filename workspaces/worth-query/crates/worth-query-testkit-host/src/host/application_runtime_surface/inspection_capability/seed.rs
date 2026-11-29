//! Native bootstrap facts for the real current grant.
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationEntityKey, WorthQueryApplicationEntitySeed,
    WorthQueryApplicationRelationSeed, WorthQueryPrimaryGraphBootstrap,
};
pub(in super::super) fn bind(graph: &mut WorthQueryPrimaryGraphBootstrap<HostIdentitySchema>) {
    graph
        .bind_entity(
            WorthQueryApplicationEntitySeed::new(
                InspectionGrant::reference(),
                WorthQueryApplicationEntityKey::new("inspection-grant").unwrap(),
            )
            .field(
                select_field::<_, _, _, InspectionGrantKey, _, _>(
                    InspectionGrants,
                    InspectionGrant,
                    InspectionGrantFacts,
                    "GrantIdentity",
                ),
                "inspection-grant".to_owned().into(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(
                    InspectionGrants,
                    InspectionGrant,
                    InspectionGrantFacts,
                    "GrantAction",
                ),
                "inspect".to_owned(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(
                    InspectionGrants,
                    InspectionGrant,
                    InspectionGrantFacts,
                    "GrantPurpose",
                ),
                "audit".to_owned(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(
                    InspectionGrants,
                    InspectionGrant,
                    InspectionGrantFacts,
                    "GrantDisclosure",
                ),
                "number".to_owned(),
            )
            .field(
                select_field::<_, _, _, bool, _, _>(
                    InspectionGrants,
                    InspectionGrant,
                    InspectionGrantFacts,
                    "GrantActive",
                ),
                true,
            )
            .field(
                select_field::<_, _, _, String, _, _>(
                    InspectionGrants,
                    InspectionGrant,
                    InspectionGrantFacts,
                    "GrantWorkflow",
                ),
                "account-001".to_owned(),
            )
            .field(
                select_field::<_, _, _, u64, _, _>(
                    InspectionGrants,
                    InspectionGrant,
                    InspectionGrantFacts,
                    "GrantNotBefore",
                ),
                0_u64,
            )
            .field(
                select_field::<_, _, _, u64, _, _>(
                    InspectionGrants,
                    InspectionGrant,
                    InspectionGrantFacts,
                    "GrantNotAfter",
                ),
                u64::MAX,
            )
            .field(
                select_field::<_, _, _, u64, _, _>(
                    InspectionGrants,
                    InspectionGrant,
                    InspectionGrantFacts,
                    "GrantDelegationLimit",
                ),
                0_u64,
            ),
        )
        .unwrap();
    graph
        .bind_relation(WorthQueryApplicationRelationSeed::new(
            Grantor::reference(),
            "inspection-grantor",
            WorthQueryApplicationEntityKey::new("host-principal").unwrap(),
            WorthQueryApplicationEntityKey::new("inspection-grant").unwrap(),
        ))
        .unwrap();
    graph
        .bind_relation(WorthQueryApplicationRelationSeed::new(
            Grantee::reference(),
            "inspection-grantee",
            WorthQueryApplicationEntityKey::new("host-principal").unwrap(),
            WorthQueryApplicationEntityKey::new("inspection-grant").unwrap(),
        ))
        .unwrap();
    graph
        .bind_relation(WorthQueryApplicationRelationSeed::new(
            GrantResource::reference(),
            "inspection-resource",
            WorthQueryApplicationEntityKey::new("inspection-grant").unwrap(),
            WorthQueryApplicationEntityKey::new("account-row").unwrap(),
        ))
        .unwrap();
}
