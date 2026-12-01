//! Installed owner-scoped child keys and their native composite indexes.
use std::collections::BTreeMap;

use worth_foundational::facade::AspectFieldLocator;
use worth_query_installation::facade::{
    ApplicationRelationOwnershipRecord, ApplicationSchemaMember, ErasedApplicationSchemaDeclaration,
};
use worth_relational::facade::{
    identity::KindId,
    indexes::{
        DerivedIndexDefinition, DerivedIndexId, DerivedIndexKind, RelatedEntityEndpoint,
        RelatedEntityOrderingDirection, RelatedEntityOrderingField,
    },
};

use super::{
    planned_field_locator, WorthQueryPrimaryGraphLayout, WorthQueryPrimaryRelationLayout,
    WorthQuerySchemaLayoutDenial,
};

/// One owned relation's `(owner, key) -> child` lookup.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryOwnedChildrenLayout {
    pub relation_kind: KindId,
    pub owner_kind: KindId,
    pub child_kind: KindId,
    pub key_aspect: String,
    pub key_field: String,
    pub key_value_type: String,
    pub key_locator: AspectFieldLocator,
    pub index_id: DerivedIndexId,
}

pub(super) fn lower_owned_children(
    schema: &ErasedApplicationSchemaDeclaration,
    relations: &BTreeMap<String, WorthQueryPrimaryRelationLayout>,
) -> Result<BTreeMap<String, WorthQueryOwnedChildrenLayout>, WorthQuerySchemaLayoutDenial> {
    let mut layouts = BTreeMap::new();
    for member in schema.members() {
        let ApplicationSchemaMember::Relation {
            relation,
            integrity,
            ..
        } = member
        else {
            continue;
        };
        let Some(owned) = &integrity.owned else {
            continue;
        };
        let installed = relations
            .get(relation)
            .ok_or_else(|| super::invalid_member(relation))?;
        layouts.insert(
            relation.clone(),
            WorthQueryOwnedChildrenLayout {
                relation_kind: installed.kind,
                owner_kind: installed.to,
                child_kind: installed.from,
                key_aspect: owned.aspect.clone(),
                key_field: owned.field.clone(),
                key_value_type: key_value_type(schema, owned)
                    .ok_or_else(|| super::invalid_member(relation))?,
                key_locator: planned_field_locator(&owned.aspect, &owned.field)?,
                index_id: DerivedIndexId(0),
            },
        );
    }
    Ok(layouts)
}

fn key_value_type(
    schema: &ErasedApplicationSchemaDeclaration,
    owned: &ApplicationRelationOwnershipRecord,
) -> Option<String> {
    schema.members().iter().find_map(|member| match member {
        ApplicationSchemaMember::Field {
            entity,
            aspect,
            field,
            value_type,
            ..
        } if *entity == owned.child && *aspect == owned.aspect && *field == owned.field => {
            Some(value_type.clone())
        }
        _ => None,
    })
}

impl WorthQueryOwnedChildrenLayout {
    /// A kind-scoped ordering index declares the key unique under each owner.
    fn index_definition(&self, relation: &str) -> DerivedIndexDefinition {
        DerivedIndexDefinition {
            index_id: DerivedIndexId(0),
            name: format!("application-owned-children.{relation}"),
            kind: DerivedIndexKind::RelatedEntityOrdering {
                relation_kind: self.relation_kind,
                parent_endpoint: RelatedEntityEndpoint::TargetParent,
                child_kind: self.child_kind,
                ordering: vec![RelatedEntityOrderingField::new(
                    self.key_locator.clone(),
                    RelatedEntityOrderingDirection::Ascending,
                )],
            },
            branch_scoped: false,
            unique_entity_kind: Some(self.child_kind),
        }
    }
}

impl WorthQueryPrimaryGraphLayout {
    pub fn register_owned_children<E>(
        &mut self,
        mut register: impl FnMut(DerivedIndexDefinition) -> Result<DerivedIndexId, E>,
    ) -> Result<(), E> {
        for (relation, owned) in &mut self.owned_children {
            owned.index_id = register(owned.index_definition(relation))?;
        }
        Ok(())
    }

    /// The installed owned-child key of `relation`, absent for other relations.
    pub fn owned_children(&self, relation: &str) -> Option<&WorthQueryOwnedChildrenLayout> {
        self.owned_children.get(relation)
    }

    /// Whether this physical relation kind carries the installed ownership law.
    pub fn is_owned_relation_kind(&self, kind: KindId) -> bool {
        self.owned_children
            .values()
            .any(|owned| owned.relation_kind == kind)
    }

    pub fn owned_children_index_ids(&self) -> impl Iterator<Item = DerivedIndexId> + '_ {
        self.owned_children.values().map(|owned| owned.index_id)
    }
}
