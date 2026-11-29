//! Install the grant used by recovery and adoption histories.
use super::super::super::entry_correction::capability::*;
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_host::facade::primary_graph::WorthQueryPrimaryGraphBootstrap;
pub(in crate::checkpoint_recovery::computation_partition::oracle) fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<CheckpointSchema>,
    scope: &str,
) {
    for set in ["even", "odd"] {
        facts::seed_owned_set(graph, scope, set);
    }
    seed_grant(graph, scope, "entry-correction-grant", 1);
    seed_grant(graph, scope, "program-adoption-grant", 2);
}
pub(in crate::checkpoint_recovery::computation_partition::oracle) fn seed_grant(
    graph: &mut WorthQueryPrimaryGraphBootstrap<CheckpointSchema>,
    scope: &str,
    grant: &str,
    action: u64,
) {
    use worth_query_host::facade::primary_graph::{
        WorthQueryApplicationEntityKey as Key, WorthQueryApplicationEntitySeed as Seed,
        WorthQueryApplicationRelationSeed as Relation,
    };
    fn key<Entity>(s: &str) -> Key<CheckpointSchema, Entity> {
        Key::new(s).unwrap()
    }
    graph
        .bind_entity(
            Seed::new(CorrectionGrant::reference(), key(grant))
                .field(
                    select_field::<_, _, _, u64, _, _>(
                        CorrectionGrantRecords,
                        CorrectionGrant,
                        CorrectionGrantFacts,
                        "CorrectionAction",
                    ),
                    action,
                )
                .field(
                    select_field::<_, _, _, u64, _, _>(
                        CorrectionGrantRecords,
                        CorrectionGrant,
                        CorrectionGrantFacts,
                        "CorrectionPurpose",
                    ),
                    action,
                )
                .field(
                    select_field::<_, _, _, u64, _, _>(
                        CorrectionGrantRecords,
                        CorrectionGrant,
                        CorrectionGrantFacts,
                        "CorrectionStatus",
                    ),
                    1,
                )
                .field(
                    select_field::<_, _, _, String, _, _>(
                        CorrectionGrantRecords,
                        CorrectionGrant,
                        CorrectionGrantFacts,
                        "CorrectionScopeKey",
                    ),
                    scope.to_owned(),
                )
                .field(
                    select_field::<_, _, _, u64, _, _>(
                        CorrectionGrantRecords,
                        CorrectionGrant,
                        CorrectionGrantFacts,
                        "CorrectionNotBefore",
                    ),
                    0,
                )
                .field(
                    select_field::<_, _, _, u64, _, _>(
                        CorrectionGrantRecords,
                        CorrectionGrant,
                        CorrectionGrantFacts,
                        "CorrectionNotAfter",
                    ),
                    u64::MAX,
                )
                .field(
                    select_field::<_, _, _, u64, _, _>(
                        CorrectionGrantRecords,
                        CorrectionGrant,
                        CorrectionGrantFacts,
                        "CorrectionDepth",
                    ),
                    0,
                ),
        )
        .unwrap();
    graph
        .bind_relation(Relation::new(
            CorrectionResource::reference(),
            format!("{grant}-resource"),
            key(grant),
            key(scope),
        ))
        .unwrap();
    graph
        .bind_relation(Relation::new(
            CorrectionGrantee::reference(),
            format!("{grant}-grantee"),
            key("model-owner"),
            key(grant),
        ))
        .unwrap();
    graph
        .bind_relation(Relation::new(
            CorrectionGrantor::reference(),
            format!("{grant}-grantor"),
            key("model-owner"),
            key(grant),
        ))
        .unwrap();
}
