use super::effect_program::WorthQueryApplicationRealizedEffect;

pub(super) fn effects_are_exact(
    actual: &[WorthQueryApplicationRealizedEffect],
    expected: &[WorthQueryApplicationRealizedEffect],
) -> bool {
    actual.len() == expected.len()
        && actual
            .iter()
            .zip(expected)
            .all(|(actual, expected)| match (actual, expected) {
                (
                    WorthQueryApplicationRealizedEffect::UpdateEntity {
                        entity,
                        entity_id,
                        fields,
                    },
                    WorthQueryApplicationRealizedEffect::UpdateEntity {
                        entity: expected_entity,
                        entity_id: expected_id,
                        fields: expected_fields,
                    },
                ) => {
                    entity == expected_entity
                        && entity_id == expected_id
                        && fields == expected_fields
                }
                (
                    WorthQueryApplicationRealizedEffect::CreateRelation {
                        fields,
                        kind,
                        key,
                        from,
                        to,
                    },
                    WorthQueryApplicationRealizedEffect::CreateRelation {
                        fields: expected_fields,
                        kind: expected_kind,
                        key: expected_key,
                        from: expected_from,
                        to: expected_to,
                    },
                ) => {
                    kind == expected_kind
                        && key == expected_key
                        && from == expected_from
                        && to == expected_to
                        && fields == expected_fields
                }
                (
                    WorthQueryApplicationRealizedEffect::CreateEntity {
                        kind,
                        key,
                        fields,
                        partition,
                        secret_fields,
                    },
                    WorthQueryApplicationRealizedEffect::CreateEntity {
                        kind: expected_kind,
                        key: expected_key,
                        fields: expected_fields,
                        partition: expected_partition,
                        secret_fields: expected_secrets,
                    },
                ) => {
                    secret_fields.is_none()
                        && expected_secrets.is_none()
                        && kind == expected_kind
                        && key == expected_key
                        && fields == expected_fields
                        && partition == expected_partition
                }
                _ => false,
            })
}

pub(super) fn lifecycle_effects_are_exact(
    actual: &[WorthQueryApplicationRealizedEffect],
    expected: &[WorthQueryApplicationRealizedEffect],
    base_count: usize,
    emission: Option<&worth_query_declaration::lifecycle_effect_derivation_authority::DerivedApplicationCapabilityLifecycleEffect>,
) -> bool {
    expected.len() == base_count
        && actual
            .get(..base_count)
            .is_some_and(|actual| effects_are_exact(actual, expected))
        && super::elevation_lifecycle_emission::lifecycle_emission_is_exact(
            actual, base_count, emission,
        )
}
