//! What a schema's declaration alone says of the policies a program declares.
use std::collections::BTreeSet;

use worth_merge_algebra::reconciler::MergePolicy;
use worth_query_declaration::facade::application_schema::{
    ApplicationFieldBindingOwnerKind as Owner, ApplicationSchema, ApplicationSchemaDeclaration,
    ApplicationSchemaMember as Member,
};

use super::policies::{CounterType, DeclaredColumn, WorthQueryMergePolicies};
use super::WorthQueryBranchMergeDenial as Denial;

impl<Schema: ApplicationSchema> WorthQueryMergePolicies<Schema> {
    /// Refuse a policy the schema cannot hold, before a Home of it is opened.
    ///
    /// Complexity: O(policies * schema members).
    pub fn check(&self, schema: &ApplicationSchemaDeclaration<Schema>) -> Result<(), Denial> {
        let members = schema.erased().members();
        let mut columns = BTreeSet::new();
        for declared in &self.columns {
            declared.check(members)?;
            let column = declared.column;
            if !columns.insert((
                column.owner() == Owner::Relation,
                column.entity(),
                column.aspect(),
                column.field(),
            )) {
                return Err(Denial::PolicyDeclaredTwice {
                    entity: Some(column.entity().to_owned()),
                    name: column.field().to_owned(),
                });
            }
        }
        let mut sets = BTreeSet::new();
        for (name, _) in &self.sets {
            let declares = |member: &Member| matches!(member, Member::Relation { relation, .. } if relation == name);
            if !members.iter().any(declares) {
                return Err(Denial::PolicyRelationNotInstalled {
                    relation: (*name).to_owned(),
                });
            }
            if !sets.insert(*name) {
                return Err(Denial::PolicyDeclaredTwice {
                    entity: None,
                    name: (*name).to_owned(),
                });
            }
        }
        Ok(())
    }
}

impl DeclaredColumn {
    fn check(&self, members: &[Member]) -> Result<(), Denial> {
        let column = self.column;
        let family = |member: &Member| match (column.owner(), member) {
            (
                Owner::Entity,
                Member::Field {
                    entity,
                    aspect,
                    field,
                    ..
                },
            ) => {
                (entity == column.entity() && aspect == column.aspect() && field == column.field())
                    .then_some(self.family)
            }
            (Owner::Relation, Member::RelationAspect { definition }) => {
                let parts = definition.parts();
                if parts.relation != column.entity() || parts.aspect != column.aspect() {
                    return None;
                }
                parts
                    .fields
                    .iter()
                    .find(|field| field.field == column.field())
                    .map(|field| field.scalar_family)
            }
            _ => None,
        };
        let Some(family) = members.iter().find_map(family) else {
            return Err(Denial::PolicyColumnNotInstalled {
                entity: column.entity().to_owned(),
                field: column.field().to_owned(),
            });
        };
        let counts = matches!(self.policy, MergePolicy::MonotonicCounter);
        if counts && (CounterType::of(family).is_none() || family != self.family) {
            return Err(Denial::CounterColumnNotInteger {
                entity: column.entity().to_owned(),
                field: column.field().to_owned(),
            });
        }
        Ok(())
    }
}
