//! Compiler-local fragment descriptors travel with the existing schema provenance.

use super::super::{
    ApplicationFieldBindingRecipe, ApplicationRelationIntegrity,
    ApplicationSchemaDeclarationDenial as Denial,
};
use super::one_of::GroupDefinition;
use super::record::Column;
use super::{Aspect, Entity, Fragment, Record, RecordBinding};
use std::any::TypeId;
use std::collections::BTreeMap;
mod field_selection;
mod record_access;
mod record_encoding;
mod relation;
mod relation_payload;
pub(in crate::application_schema) use record_access::{expand_record_access, RecordAccess};

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FragmentCatalog {
    definitions: BTreeMap<TypeId, FragmentDefinition>,
    extension_paths: std::collections::BTreeSet<String>,
    member_names: BTreeMap<(String, String), String>,
    native_aspects: BTreeMap<u64, String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FragmentDefinition {
    path: String,
    entities: BTreeMap<TypeId, String>,
    aspects: BTreeMap<(TypeId, TypeId), AspectDefinition>,
    groups: BTreeMap<(TypeId, TypeId), GroupDefinition>,
    relations: BTreeMap<(TypeId, TypeId), RelationDefinition>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AspectDefinition {
    path: String,
    entity: String,
    name: String,
    meaning: String,
    binding: RecordBinding,
    fields: Vec<RecordFieldDefinition>,
    optional: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecordFieldDefinition {
    pub(super) content: Option<super::super::ApplicationContentBindingRecipe>,
    pub(super) secret: Option<super::SecretFieldDeclaration>,
    pub(super) path: String,
    pub(super) recipe: ApplicationFieldBindingRecipe,
    pub(super) presence: super::super::ApplicationFieldPresence,
    pub(super) internal_presence: bool,
    pub(super) posture: super::ColumnPosture,
    pub(super) within_optional_record: bool,
    pub(super) optional_record_type: Option<TypeId>,
    pub(super) equality: bool,
    pub(super) unique: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RelationDefinition {
    pub name: String,
    pub from: String,
    pub to: String,
    pub integrity: ApplicationRelationIntegrity,
}

impl FragmentCatalog {
    pub fn secret_fields(&self) -> impl Iterator<Item = &RecordFieldDefinition> {
        self.definitions
            .values()
            .flat_map(|fragment| fragment.aspects.values())
            .flat_map(|aspect| &aspect.fields)
            .filter(|field| field.secret.is_some())
    }

    /// SDK structural columns, compiled once into the Native layout.
    #[doc(hidden)]
    pub fn presence_field(&self, entity: &str, aspect: &str) -> Option<&RecordFieldDefinition> {
        self.definitions
            .values()
            .flat_map(|fragment| fragment.aspects.values())
            .find(|row| row.entity == entity && row.name == aspect)
            .and_then(|row| row.fields.iter().find(|field| field.root_presence()))
    }
    /// Scalar writes must preserve the owning optional record as a unit.
    #[doc(hidden)]
    pub fn optional_record_fields(
        &self,
    ) -> impl Iterator<Item = &super::super::ApplicationFieldBindingLocus> {
        self.definitions
            .values()
            .flat_map(|fragment| fragment.aspects.values())
            .flat_map(|aspect| &aspect.fields)
            .filter(|field| field.within_optional_record)
            .map(|field| field.recipe.locus())
    }

    pub(crate) fn internal_field(
        &self,
        locus: &super::super::ApplicationFieldBindingLocus,
    ) -> bool {
        self.definitions
            .values()
            .flat_map(|fragment| fragment.aspects.values())
            .flat_map(|aspect| &aspect.fields)
            .any(|field| field.internal_presence && field.recipe.locus() == locus)
    }
    pub fn fragment<F: Fragment>(&self, _: F) -> Option<&FragmentDefinition> {
        self.fragment_type::<F>()
    }

    #[inline(always)]
    pub fn fragment_type<F: Fragment>(&self) -> Option<&FragmentDefinition> {
        self.definitions.get(&TypeId::of::<F>())
    }

    pub(crate) fn register<F: Fragment>(&mut self, path: &str) -> Result<(), Denial> {
        if self.definitions.contains_key(&TypeId::of::<F>()) {
            return Err(Denial::DuplicateFragmentMember {
                path: path.to_owned(),
            });
        }
        self.definitions.insert(
            TypeId::of::<F>(),
            FragmentDefinition {
                path: path.to_owned(),
                entities: BTreeMap::new(),
                aspects: BTreeMap::new(),
                groups: BTreeMap::new(),
                relations: BTreeMap::new(),
            },
        );
        Ok(())
    }

    fn owner(&mut self, entity_path: &str) -> Result<&mut FragmentDefinition, Denial> {
        let (fragment, _) = entity_path.rsplit_once('.').ok_or(Denial::MissingEntity)?;
        self.definitions
            .values_mut()
            .find(|definition| definition.path == fragment)
            .ok_or(Denial::MissingEntity)
    }

    pub(crate) fn entity<E: Entity>(&mut self, entity_path: &str) -> Result<(), Denial> {
        self.owner(entity_path)?
            .entities
            .insert(TypeId::of::<E>(), E::NAME.to_owned());
        Ok(())
    }

    pub(crate) fn extension<E: Entity>(&mut self, path: &str, owner: &str) -> Result<(), Denial> {
        if self
            .owner(owner)?
            .entities
            .get(&TypeId::of::<E>())
            .map(String::as_str)
            != Some(E::NAME)
        {
            return Err(Denial::UndeclaredExtensionEntity {
                path: path.to_owned(),
            });
        }
        self.extension_paths.insert(path.to_owned());
        self.owner(path)?
            .entities
            .insert(TypeId::of::<E>(), E::NAME.to_owned());
        Ok(())
    }

    pub(crate) fn aspect<Set: Record<A::Row>, A: Aspect>(
        &mut self,
        entity_path: &str,
        entity: &str,
        columns: &[Column],
        optional: bool,
    ) -> Result<AspectDefinition, Denial> {
        let entity_type = self
            .owner(entity_path)?
            .entities
            .iter()
            .find(|(_, name)| name.as_str() == entity)
            .map(|(key, _)| *key)
            .ok_or(Denial::MissingEntity)?;
        super::super::identifier_validation::validate_simple_identifier(A::NAME)?;
        let path = format!("{entity_path}.{}", A::NAME);
        let key = (entity.to_owned(), A::NAME.to_owned());
        if let Some(first) = self.member_names.get(&key) {
            return Err(
                if first == &path && !self.extension_paths.contains(entity_path) {
                    Denial::DuplicateFragmentMember { path }
                } else {
                    Denial::DuplicateExtensionMember {
                        first: first.clone(),
                        path,
                    }
                },
            );
        }
        self.member_names.insert(key, path.clone());
        let native_identity = super::identity::native_aspect_identity(entity, A::NAME);
        if let Some(first) = self.native_aspects.get(&native_identity) {
            return Err(if first == &path {
                Denial::DuplicateFragmentMember { path }
            } else {
                Denial::FragmentIdentityCollision {
                    identity: native_identity,
                    first: first.clone(),
                    second: path,
                }
            });
        }
        self.native_aspects.insert(native_identity, path.clone());
        let name = super::native_aspect_name(entity, A::NAME);
        let mut fields: Vec<_> = columns
            .iter()
            .map(|column| RecordFieldDefinition {
                content: column.content.clone(),
                secret: column.secret,
                path: format!("{entity_path}.{}.{}", A::NAME, column.path),
                recipe: (column.recipe)(super::super::ApplicationFieldBindingLocus::new(
                    entity,
                    &name,
                    &column.path,
                )),
                presence: column.presence,
                internal_presence: super::record_presence::is_marker(&column.path),
                posture: column.posture,
                within_optional_record: column.within_optional_record,
                optional_record_type: column.optional_record_type,
                equality: column.equality,
                unique: column.unique,
            })
            .collect();
        if let Some(field) = fields.iter().find(|field| !field.valid_secret(entity)) {
            return Err(Denial::InvalidRecord {
                path: field.path.clone(),
            });
        }
        if fields
            .iter()
            .all(|field| field.presence == super::super::ApplicationFieldPresence::Optional)
        {
            fields.push(super::record_presence::definition(
                entity,
                &name,
                &format!("{entity_path}.{}", A::NAME),
            ));
        }
        let definition = AspectDefinition {
            path: format!("{entity_path}.{}", A::NAME),
            entity: entity.to_owned(),
            name,
            meaning: A::NAME.to_owned(),
            binding: RecordBinding::record::<Set, A::Row>(),
            fields,
            optional,
        };
        self.owner(entity_path)?
            .aspects
            .insert((entity_type, TypeId::of::<A>()), definition.clone());
        Ok(definition)
    }

    pub(crate) fn group(
        &mut self,
        entity_path: &str,
        entity: &str,
        group: GroupDefinition,
    ) -> Result<(), Denial> {
        let mut rows = std::collections::BTreeSet::new();
        for case in group.cases() {
            if !rows.insert(case.row_type()) {
                return Err(Denial::DuplicateOneOfRow {
                    entity: entity_path.to_owned(),
                    group: group.name(),
                    row: case.row_name(),
                });
            }
        }
        let owner = self.owner(entity_path)?;
        let entity_type = owner
            .entities
            .iter()
            .find(|(_, name)| name.as_str() == entity)
            .map(|(key, _)| *key)
            .ok_or(Denial::MissingEntity)?;
        owner.groups.insert((entity_type, group.marker()), group);
        Ok(())
    }
}

mod lookup;

impl AspectDefinition {
    pub fn path(&self) -> &str {
        &self.path
    }
    pub fn entity(&self) -> &str {
        &self.entity
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn meaning(&self) -> &str {
        &self.meaning
    }
    pub fn binding(&self) -> &RecordBinding {
        &self.binding
    }
    pub fn fields(&self) -> &[RecordFieldDefinition] {
        &self.fields
    }
    pub fn optional(&self) -> bool {
        self.optional
    }
}

impl RecordFieldDefinition {
    pub fn secret(&self) -> Option<super::SecretFieldDeclaration> {
        self.secret
    }

    fn valid_secret(&self, entity: &str) -> bool {
        match self.secret {
            None => !self.recipe.is_secret_field(),
            Some(secret) => {
                self.recipe.is_secret_field()
                    && secret.ability_scope == entity
                    && secret.read_secret_ability != "Read"
                    && !self.equality
                    && !self.unique
                    && !self.within_optional_record
                    && worth_foundational::facade::KmsScopeName::new(secret.kms_scope).is_some()
            }
        }
    }

    pub fn content_format(&self) -> Option<&super::super::ApplicationContentBindingRecipe> {
        self.content.as_ref()
    }
    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn recipe(&self) -> &ApplicationFieldBindingRecipe {
        &self.recipe
    }
    pub fn presence(&self) -> super::super::ApplicationFieldPresence {
        self.presence
    }
    pub fn internal_presence(&self) -> bool {
        self.internal_presence
    }
    pub fn writable(&self) -> bool {
        self.posture.writable()
    }
    pub fn posture(&self) -> super::ColumnPosture {
        self.posture
    }
    pub fn within_optional_record(&self) -> bool {
        self.within_optional_record
    }
    pub fn root_presence(&self) -> bool {
        self.internal_presence && self.recipe.locus().field() == super::record_presence::COLUMN
    }
    pub fn equality(&self) -> bool {
        self.equality
    }
    pub(crate) fn unique(&self) -> bool {
        self.unique
    }
}

#[cfg(test)]
mod tests;
