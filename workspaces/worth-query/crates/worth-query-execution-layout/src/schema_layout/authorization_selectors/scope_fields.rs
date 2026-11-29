//! Scope selectors retain one compiled field set and references from capability operations.
use super::{
    include_entity_fields, insert, ApplicationOperationDecisionReadTarget as Target,
    ApplicationSchemaMember as Member, EntityFields,
};
use std::collections::BTreeMap;
use std::sync::Arc;

pub(super) type SharedSelectorFields = BTreeMap<String, Vec<Arc<EntityFields>>>;

pub(super) fn lower(
    scopes: Vec<&Member>,
    scope_references: Vec<(&str, &str)>,
    equality_fields: &EntityFields,
    capabilities: &BTreeMap<String, EntityFields>,
) -> SharedSelectorFields {
    let definitions = scopes
        .into_iter()
        .filter_map(|member| {
            let Member::DecisionReadScope { definition } = member else {
                return None;
            };
            let mut fields = EntityFields::new();
            for target in definition.targets() {
                insert_target(equality_fields, &mut fields, target);
            }
            Some((definition.identity(), Arc::new(fields)))
        })
        .collect::<BTreeMap<_, _>>();
    let mut references = SharedSelectorFields::new();
    for (operation, scope) in scope_references {
        if capabilities.contains_key(operation)
            && let Some(fields) = definitions.get(scope)
        {
            references
                .entry(operation.to_owned())
                .or_default()
                .push(Arc::clone(fields));
        }
    }
    references
}

pub(super) fn insert_target(
    equality_fields: &EntityFields,
    selected: &mut EntityFields,
    target: &Target,
) {
    match target {
        Target::Field {
            entity,
            aspect,
            field,
        } => insert(selected, entity, aspect, field),
        Target::Entity { entity } => include_entity_fields(equality_fields, selected, entity),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use worth_query_declaration::archive_decode_authority::ARCHIVE_DECODE;
    use worth_query_declaration::facade::application_schema::ApplicationDecisionReadScopeMeaning;

    #[test]
    fn shared_selector_fields_keep_exact_membership_and_one_allocation() {
        let definition = ApplicationDecisionReadScopeMeaning::from_untrusted_parts(
            ARCHIVE_DECODE,
            vec![Target::Field {
                entity: "Record".into(),
                aspect: "Facts".into(),
                field: "Allowed".into(),
            }],
            Vec::new(),
        )
        .unwrap();
        let scope = Member::DecisionReadScope { definition };
        let Member::DecisionReadScope { definition } = &scope else {
            unreachable!()
        };
        let scope_references = ["Read", "Inspect", "NotACapability"]
            .into_iter()
            .map(|operation| (operation, definition.identity()))
            .collect();
        let capabilities = ["Read", "Inspect", "Other"]
            .into_iter()
            .map(|name| (name.into(), EntityFields::new()))
            .collect();
        let references = lower(
            vec![&scope],
            scope_references,
            &EntityFields::new(),
            &capabilities,
        );
        assert!(Arc::ptr_eq(
            &references["Read"][0],
            &references["Inspect"][0]
        ));
        assert!(super::super::contains(
            &references["Read"][0],
            "Record",
            "Facts",
            "Allowed"
        ));
        assert!(!super::super::contains(
            &references["Read"][0],
            "Record",
            "Facts",
            "Outside"
        ));
        assert!(!references.contains_key("Other"));
        assert!(!references.contains_key("NotACapability"));
    }
}
