//! Schema-member lookups shared by typed binding catalog compilation.
use std::collections::BTreeMap;

use worth_query_declaration::facade::application_schema::{
    ApplicationOperationBodyProgram, ApplicationOperationDecisionReadTarget,
    ApplicationSchemaMember as Member,
};

#[derive(Default)]
pub(crate) struct InstalledBindingMembers<'a> {
    fields: BTreeMap<(&'a str, &'a str, &'a str), Vec<&'a Member>>,
    principals: BTreeMap<&'a str, Vec<&'a Member>>,
    bodies: BTreeMap<&'a str, Vec<&'a ApplicationOperationBodyProgram>>,
    decision_reads: BTreeMap<&'a str, Vec<&'a Member>>,
    decision_read_scopes: BTreeMap<&'a str, &'a [ApplicationOperationDecisionReadTarget]>,
}

impl<'a> InstalledBindingMembers<'a> {
    pub(super) fn new(members: &'a [Member]) -> Self {
        let mut index = Self::default();
        for member in members {
            match member {
                Member::Field {
                    entity,
                    aspect,
                    field,
                    ..
                } => index
                    .fields
                    .entry((entity.as_str(), aspect.as_str(), field.as_str()))
                    .or_default()
                    .push(member),
                Member::PrincipalBinding { binding, .. } => index
                    .principals
                    .entry(binding.as_str())
                    .or_default()
                    .push(member),
                Member::OperationBody { operation, body } => index
                    .bodies
                    .entry(operation.as_str())
                    .or_default()
                    .push(body),
                Member::OperationDecisionRead { operation, .. }
                | Member::OperationDecisionReadScope { operation, .. } => index
                    .decision_reads
                    .entry(operation.as_str())
                    .or_default()
                    .push(member),
                Member::DecisionReadScope { definition } => {
                    index
                        .decision_read_scopes
                        .entry(definition.identity())
                        .or_insert(definition.targets());
                }
                _ => {}
            }
        }
        index
    }

    pub(crate) fn fields<'b>(
        &'b self,
        entity: &'b str,
        aspect: &'b str,
        field: &'b str,
    ) -> &'b [&'a Member] {
        self.fields
            .get(&(entity, aspect, field))
            .map_or(&[], Vec::as_slice)
    }

    pub(crate) fn principals(&self, binding: &str) -> &[&'a Member] {
        self.principals.get(binding).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn bodies(&self, operation: &str) -> &[&'a ApplicationOperationBodyProgram] {
        self.bodies.get(operation).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn decision_read_targets(
        &self,
        operation: &str,
    ) -> impl Iterator<Item = &'a ApplicationOperationDecisionReadTarget> {
        self.decision_reads
            .get(operation)
            .into_iter()
            .flatten()
            .flat_map(|member| match member {
                Member::OperationDecisionRead { target, .. } => std::slice::from_ref(target),
                Member::OperationDecisionReadScope { scope, .. } => self
                    .decision_read_scopes
                    .get(scope.as_str())
                    .copied()
                    .unwrap_or(&[]),
                _ => &[],
            })
    }
}
