//! The canonical, sorted projection of a Home's installed declaration and its
//! program's declared merge policies.

use std::collections::BTreeMap;

use worth_query_declaration::facade::application_schema::{
    ApplicationSchemaMember as Member, ErasedApplicationSchemaDeclaration,
};
use worth_query_execution::facade::branch_merge::{
    DeclaredColumnOwner, DeclaredColumnPolicy, MergePoliciesDescription,
};

use super::catalog::{
    AspectDescriptor, EntityDescriptor, FieldDescriptor, FieldMergePolicySummary, SchemaCatalog,
};

mod contracts;
mod operations;
mod relations;
mod step_plans;

type ColumnKey = (DeclaredColumnOwner, String, String, String);

/// Declared column policies by owner kind, owner, aspect and field.
struct ColumnPolicies(BTreeMap<ColumnKey, DeclaredColumnPolicy>);

impl ColumnPolicies {
    fn of(description: &MergePoliciesDescription) -> Self {
        Self(
            description
                .columns
                .iter()
                .map(|column| {
                    let key = (
                        column.owner,
                        column.owner_name.clone(),
                        column.aspect.clone(),
                        column.field.clone(),
                    );
                    (key, column.policy)
                })
                .collect(),
        )
    }

    /// A column the program does not name fails on conflict.
    fn field(
        &self,
        owner: DeclaredColumnOwner,
        owner_name: &str,
        aspect: &str,
        field: &str,
    ) -> FieldMergePolicySummary {
        let key = (
            owner,
            owner_name.to_owned(),
            aspect.to_owned(),
            field.to_owned(),
        );
        match self.0.get(&key) {
            None => FieldMergePolicySummary::FailOnConflict,
            Some(DeclaredColumnPolicy::MonotonicCounter) => {
                FieldMergePolicySummary::MonotonicCounter
            }
            Some(DeclaredColumnPolicy::Custom {
                name,
                version,
                laws,
            }) => FieldMergePolicySummary::Custom {
                name,
                version: *version,
                laws: *laws,
            },
        }
    }
}

pub(super) fn project(
    declaration: &ErasedApplicationSchemaDeclaration,
    policies: &MergePoliciesDescription,
) -> SchemaCatalog {
    let members = declaration.members();
    let columns = ColumnPolicies::of(policies);
    SchemaCatalog {
        schema_owner: declaration.owner().to_owned(),
        schema_name: declaration.name().to_owned(),
        major: declaration.major(),
        minor: declaration.minor(),
        entities: entities(members, &columns),
        relations: relations::relations(members, &columns, policies),
        invariants: contracts::invariants(members),
        managed_indexes: contracts::managed_indexes(members),
        operations: operations::operations(members),
        authorization: contracts::authorization(members),
        name_schemes: name_schemes(members),
    }
}

fn entities(members: &[Member], columns: &ColumnPolicies) -> Vec<EntityDescriptor> {
    let mut entities = BTreeMap::<&str, EntityDescriptor>::new();
    for member in members {
        record_entity_member(&mut entities, member, columns);
    }
    entities
        .into_values()
        .map(|mut entity| {
            entity.aspects.sort_by(|a, b| a.aspect_id.cmp(&b.aspect_id));
            sort_fields(&mut entity.fields);
            entity
        })
        .collect()
}

fn entity<'m, 'e>(
    entities: &'e mut BTreeMap<&'m str, EntityDescriptor>,
    name: &'m str,
) -> &'e mut EntityDescriptor {
    entities.entry(name).or_insert_with(|| EntityDescriptor {
        name: name.to_owned(),
        aspects: Vec::new(),
        fields: Vec::new(),
    })
}

fn record_entity_member<'m>(
    entities: &mut BTreeMap<&'m str, EntityDescriptor>,
    member: &'m Member,
    columns: &ColumnPolicies,
) {
    match member {
        Member::Entity { entity: name } => {
            entity(entities, name);
        }
        Member::Aspect {
            absence,
            entity: name,
            aspect,
            identity,
            revision,
        } => entity(entities, name).aspects.push(AspectDescriptor {
            aspect_id: aspect.clone(),
            identity: identity.0,
            absence_law: format!("{absence:?}"),
            revision: revision.0,
        }),
        Member::Field {
            entity: name,
            aspect,
            field,
            scalar_family,
            value_type,
            writable,
            equality_queryable,
            unique,
            ..
        } => entity(entities, name).fields.push(FieldDescriptor {
            aspect: aspect.clone(),
            name: field.clone(),
            value_type: value_type.clone(),
            scalar_family: format!("{scalar_family:?}"),
            unique: *unique,
            equality_queryable: *equality_queryable,
            writable: *writable,
            merge_policy: columns.field(DeclaredColumnOwner::Entity, name, aspect, field),
        }),
        _ => {}
    }
}

pub(super) fn sort_fields(fields: &mut [FieldDescriptor]) {
    fields.sort_by(|a, b| (&a.aspect, &a.name).cmp(&(&b.aspect, &b.name)));
}

fn name_schemes(members: &[Member]) -> Vec<String> {
    let mut schemes: Vec<_> = members
        .iter()
        .filter_map(|member| match member {
            Member::ApplicationNameScheme { definition } => Some(definition.scheme_id()),
            Member::ApplicationGroupNameScheme { definition } => {
                Some(definition.name_scheme().scheme_id())
            }
            _ => None,
        })
        .map(str::to_owned)
        .collect();
    schemes.sort();
    schemes.dedup();
    schemes
}
