use worth_query_decl::facade::application_schema::fragment::select_field;
pub use worth_query_host::facade::{declaration, domain, primary_graph};

pub use super::super::schema::*;

worth_query_decl::facade::worth_query_principal_issuer!(IssuerExampleIssuer);

pub fn seed_graph(
    graph: &mut primary_graph::WorthQueryPrimaryGraphBootstrap<TemporalHostSchema>,
    principal_binding: &domain::WorthQueryInstalledPrincipalBinding<
        TemporalHostSchema,
        TemporalPrincipalBinding,
        ExternalMapping,
        Principal,
        u64,
        declaration::application_schema::U64ApplicationValueBinding,
    >,
    gate: &str,
    unrelated_row_count: usize,
    intent_row_count: usize,
    include_live_relations: bool,
) {
    graph
        .bind_principal(
            principal_binding,
            primary_graph::WorthQueryApplicationPrincipalKey::new("temporal-host").unwrap(),
            1_u64,
            declaration::authentication::WorthQueryExternalPrincipalIdentity::new(
                IssuerExampleIssuer,
                "temporal-host",
            )
            .unwrap(),
            declaration::authentication::WorthQueryPrincipalMappingStatus::Enabled,
        )
        .unwrap();
    for ordinal in 1..=intent_row_count {
        let row = format!("intent-row-{ordinal}");
        let identity = format!("intent-{ordinal}");
        graph
            .bind_entity(
                primary_graph::WorthQueryApplicationEntitySeed::new(
                    TemporalIntent::reference(),
                    primary_graph::WorthQueryApplicationEntityKey::new(row.clone()).unwrap(),
                )
                .field(
                    select_field::<_, _, _, String, _, _>(
                        TemporalModel,
                        TemporalIntent,
                        IntentFacts,
                        "IntentIdentityField",
                    ),
                    identity,
                )
                .field(
                    select_field::<_, _, _, u64, _, _>(
                        TemporalModel,
                        TemporalIntent,
                        IntentFacts,
                        "IntentRevisionField",
                    ),
                    1_u64,
                )
                .field(
                    select_field::<_, _, _, u64, _, _>(
                        TemporalModel,
                        TemporalIntent,
                        IntentFacts,
                        "IntentDueField",
                    ),
                    5_u64,
                )
                .field(
                    select_field::<_, _, _, String, _, _>(
                        TemporalModel,
                        TemporalIntent,
                        IntentFacts,
                        "IntentLifecycleField",
                    ),
                    "active".to_string(),
                )
                .field(
                    select_field::<_, _, _, String, _, _>(
                        TemporalModel,
                        TemporalIntent,
                        IntentFacts,
                        "IntentInputField",
                    ),
                    "payload".to_string(),
                )
                .field(
                    select_field::<_, _, _, String, _, _>(
                        TemporalModel,
                        TemporalIntent,
                        IntentFacts,
                        "IntentGateField",
                    ),
                    gate.to_string(),
                )
                .field(
                    select_field::<_, _, _, String, _, _>(
                        TemporalModel,
                        TemporalIntent,
                        IntentFacts,
                        "IntentSharedGateField",
                    ),
                    "ready".to_string(),
                )
                .field(
                    select_field::<_, _, _, String, _, _>(
                        TemporalModel,
                        TemporalIntent,
                        IntentFacts,
                        "IntentEffectField",
                    ),
                    "pending".to_string(),
                ),
            )
            .unwrap();
        grant_intent_editor(graph, &row);
        if include_live_relations {
            graph
                .bind_relation(primary_graph::WorthQueryApplicationRelationSeed::new(
                    IntentLiveTarget::reference(),
                    format!("intent-live-target-{ordinal}"),
                    primary_graph::WorthQueryApplicationEntityKey::new(row.clone()).unwrap(),
                    primary_graph::WorthQueryApplicationEntityKey::new(row).unwrap(),
                ))
                .unwrap();
        }
    }
    for ordinal in 0..unrelated_row_count {
        graph
            .bind_entity(
                primary_graph::WorthQueryApplicationEntitySeed::new(
                    UnrelatedRecord::reference(),
                    primary_graph::WorthQueryApplicationEntityKey::new(format!(
                        "unrelated-{ordinal}"
                    ))
                    .unwrap(),
                )
                .field(
                    select_field::<_, _, _, u64, _, _>(
                        TemporalModel,
                        UnrelatedRecord,
                        UnrelatedFacts,
                        "UnrelatedValueField",
                    ),
                    ordinal as u64,
                ),
            )
            .unwrap();
    }
}

pub(in super::super) fn grant_intent_editor(
    graph: &mut primary_graph::WorthQueryPrimaryGraphBootstrap<TemporalHostSchema>,
    row: &str,
) {
    graph
        .bind_relation(primary_graph::WorthQueryApplicationRelationSeed::new(
            TemporalIntentEditor::reference(),
            format!("{row}-editor"),
            primary_graph::WorthQueryApplicationEntityKey::new(row).unwrap(),
            primary_graph::WorthQueryApplicationEntityKey::new("temporal-host").unwrap(),
        ))
        .unwrap();
}
