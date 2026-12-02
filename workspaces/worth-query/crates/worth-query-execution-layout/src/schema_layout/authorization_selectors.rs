//! Selector dependencies lowered from the installed scope, decision-read and elevation contracts.
use super::WorthQueryPrimaryGraphLayout;
use std::collections::{BTreeMap, BTreeSet};
use worth_query_declaration::facade::application_schema::ApplicationOperationDecisionReadTarget;
use worth_query_installation::facade::ApplicationSchemaMember;

mod scope_fields;
type EntityFields = BTreeMap<String, BTreeMap<String, BTreeSet<String>>>;
#[derive(Debug)]
pub(super) struct WorthQueryAuthorizationSelectors {
    fields: BTreeMap<String, EntityFields>,
    shared_fields: scope_fields::SharedSelectorFields,
}
/// Classifies selector inputs while layout construction visits schema members.
#[derive(Default)]
pub(super) struct SelectorMembers<'a> {
    equality_fields: EntityFields,
    operations: BTreeMap<String, EntityFields>,
    sources: Vec<&'a ApplicationSchemaMember>,
    scopes: Vec<&'a ApplicationSchemaMember>,
    scope_references: Vec<(&'a str, &'a str)>,
}

impl<'a> SelectorMembers<'a> {
    pub(super) fn collect(&mut self, member: &'a ApplicationSchemaMember) {
        match member {
            ApplicationSchemaMember::Field {
                entity,
                aspect,
                field,
                equality_queryable: true,
                ..
            } => insert(&mut self.equality_fields, entity, aspect, field),
            ApplicationSchemaMember::ApplicationCapability { contract } => {
                self.operations
                    .entry(contract.operation().to_owned())
                    .or_default();
                self.sources.push(member);
            }
            ApplicationSchemaMember::OperationDecisionRead { .. }
            | ApplicationSchemaMember::ApplicationMutation { .. } => self.sources.push(member),
            ApplicationSchemaMember::DecisionReadScope { .. } => self.scopes.push(member),
            ApplicationSchemaMember::OperationDecisionReadScope { operation, scope } => {
                self.scope_references.push((operation, scope.as_str()));
            }
            _ => {}
        }
    }

    pub(super) fn lower(self) -> WorthQueryAuthorizationSelectors {
        let Self {
            equality_fields,
            mut operations,
            sources,
            scopes,
            scope_references,
        } = self;
        for member in sources {
            match member {
                ApplicationSchemaMember::OperationDecisionRead { operation, target } => {
                    if let Some(selected) = operations.get_mut(operation) {
                        scope_fields::insert_target(&equality_fields, selected, target);
                    }
                }
                ApplicationSchemaMember::ApplicationMutation { description } => {
                    let parts = description.parts();
                    if let Some(selected) = operations.get_mut(&parts.operation) {
                        let scope = &parts.scope;
                        insert(selected, &scope.entity, &scope.aspect, &scope.field);
                    }
                }
                ApplicationSchemaMember::ApplicationCapability { contract } => {
                    lower_capability_selectors(contract, &equality_fields, &mut operations);
                }
                _ => unreachable!("only selector sources are collected"),
            }
        }
        let shared_fields =
            scope_fields::lower(scopes, scope_references, &equality_fields, &operations);
        WorthQueryAuthorizationSelectors {
            fields: operations,
            shared_fields,
        }
    }
}

fn lower_capability_selectors(
    contract: &worth_query_declaration::facade::application_capability::ErasedApplicationCapabilityContract,
    equality_fields: &EntityFields,
    operations: &mut BTreeMap<String, EntityFields>,
) {
    if let Some(revocation) = contract.delegation().revocation()
        && let Some(selected) = operations.get_mut(revocation.operation().operation())
    {
        // Installation derives these native reads and the resource selector.
        use worth_query_declaration::facade::application_capability::application_capability_revocation_decision_reads;
        for target in application_capability_revocation_decision_reads(contract)
            .into_iter()
            .flatten()
        {
            if let ApplicationOperationDecisionReadTarget::Field {
                entity,
                aspect,
                field,
            } = target
            {
                insert(selected, &entity, &aspect, &field);
            }
        }
        include_entity_fields(equality_fields, selected, contract.target().resource().to());
        include_entity_fields(
            equality_fields,
            selected,
            contract.target().resource_path().scope_entity(),
        );
    }
    if let Some(elevation) = contract.elevation().definition() {
        // Lifecycle resource selection follows the declared resource relation and
        // any context-rooted capability resource path.
        for transition in elevation.lifecycle().transitions() {
            if let Some(selected) = operations.get_mut(transition.operation().operation()) {
                if let Some(resource) = elevation.resource_relation() {
                    include_entity_fields(equality_fields, selected, resource.to());
                }
                if contract.target().resource_path().root_slot().is_some() {
                    include_entity_fields(
                        equality_fields,
                        selected,
                        contract.target().resource().to(),
                    );
                    include_entity_fields(
                        equality_fields,
                        selected,
                        contract.target().resource_path().scope_entity(),
                    );
                }
            }
        }
        let field = elevation.identity();
        insert(
            operations
                .get_mut(contract.operation())
                .expect("capability operation collected"),
            field.entity(),
            field.aspect(),
            field.field(),
        );
    }
}

fn include_entity_fields(index: &EntityFields, selected: &mut EntityFields, entity: &str) {
    if let Some(fields) = index.get(entity) {
        let selected = selected.entry(entity.to_owned()).or_default();
        for (aspect, fields) in fields {
            selected
                .entry(aspect.clone())
                .or_default()
                .extend(fields.iter().cloned());
        }
    }
}

fn insert(selected: &mut EntityFields, entity: &str, aspect: &str, field: &str) {
    selected
        .entry(entity.to_owned())
        .or_default()
        .entry(aspect.to_owned())
        .or_default()
        .insert(field.to_owned());
}
impl WorthQueryPrimaryGraphLayout {
    pub fn authorization_selector_is_declared(
        &self,
        operation: &str,
        entity: &str,
        aspect: &str,
        field: &str,
    ) -> bool {
        self.authorization_selectors
            .fields
            .get(operation)
            .is_some_and(|fields| contains(fields, entity, aspect, field))
            || self
                .authorization_selectors
                .shared_fields
                .get(operation)
                .is_some_and(|scopes| {
                    scopes
                        .iter()
                        .any(|fields| contains(fields, entity, aspect, field))
                })
    }
}

fn contains(fields: &EntityFields, entity: &str, aspect: &str, field: &str) -> bool {
    fields
        .get(entity)
        .and_then(|aspects| aspects.get(aspect))
        .is_some_and(|fields| fields.contains(field))
}
