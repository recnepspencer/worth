use super::{planned_field_locator, WorthQuerySchemaLayoutDenial};
use crate::denial::WorthQuerySchemaLayoutDenialKind;
use std::collections::BTreeMap;
use worth_foundational::facade::{AspectContract, AspectFieldLocator};
use worth_query_installation::facade::{
    ApplicationFieldBindingOwnerKind, ApplicationSchemaMember, ErasedApplicationSchemaDeclaration,
    WorthQueryInstalledApplicationSchemaContractCatalog,
};
use worth_relational::facade::indexes::{DerivedIndexDefinition, DerivedIndexId, DerivedIndexKind};

#[derive(Debug, Default)]
pub(super) struct ApplicationRelationPayloadLayout {
    relations: BTreeMap<String, BTreeMap<String, RelationAspect>>,
}
#[derive(Debug)]
struct RelationAspect {
    contract: AspectContract,
    fields: BTreeMap<String, RelationField>,
}
#[derive(Debug)]
struct RelationField {
    locator: AspectFieldLocator,
    equality: EqualityIndex,
}
#[derive(Debug)]
enum EqualityIndex {
    Unindexed,
    Declared,
    Installed(DerivedIndexId),
}
impl ApplicationRelationPayloadLayout {
    pub(super) fn lower(
        catalog: &WorthQueryInstalledApplicationSchemaContractCatalog,
        declaration: &ErasedApplicationSchemaDeclaration,
    ) -> Result<Self, WorthQuerySchemaLayoutDenial> {
        let mut relations = BTreeMap::<String, BTreeMap<String, RelationAspect>>::new();
        for installed in catalog.contracts().filter(|value| {
            value.locus().owner_kind() == ApplicationFieldBindingOwnerKind::Relation
        }) {
            let locus = installed.locus();
            let fields = installed
                .fields()
                .map(|field| {
                    Ok((
                        field.as_str().to_owned(),
                        RelationField {
                            locator: planned_field_locator(
                                locus.aspect().as_str(),
                                field.as_str(),
                            )?,
                            equality: EqualityIndex::Unindexed,
                        },
                    ))
                })
                .collect::<Result<_, WorthQuerySchemaLayoutDenial>>()?;
            relations
                .entry(locus.record_name().to_owned())
                .or_default()
                .insert(
                    locus.aspect().as_str().to_owned(),
                    RelationAspect {
                        contract: installed.contract().clone(),
                        fields,
                    },
                );
        }
        for member in declaration.members() {
            let ApplicationSchemaMember::RelationAspect { definition } = member else {
                continue;
            };
            let parts = definition.parts();
            for field in parts.fields.iter().filter(|field| field.equality_queryable) {
                let installed = relations
                    .get_mut(&parts.relation)
                    .and_then(|aspects| aspects.get_mut(&parts.aspect))
                    .and_then(|aspect| aspect.fields.get_mut(&field.field))
                    .ok_or_else(|| {
                        WorthQuerySchemaLayoutDenial::new(
                            WorthQuerySchemaLayoutDenialKind::InvalidSchemaMember,
                            &field.field,
                        )
                    })?;
                installed.equality = EqualityIndex::Declared;
            }
        }
        Ok(Self { relations })
    }
}

impl super::WorthQueryPrimaryGraphLayout {
    pub fn relation_equality_index(
        &self,
        relation: &str,
        aspect: &str,
        field: &str,
    ) -> Option<DerivedIndexId> {
        let field = self
            .relation_payload
            .relations
            .get(relation)?
            .get(aspect)?
            .fields
            .get(field)?;
        field.index()
    }

    pub fn register_relation_equality_indexes<E>(
        &mut self,
        mut register: impl FnMut(DerivedIndexDefinition) -> Result<DerivedIndexId, E>,
    ) -> Result<(), E> {
        for (relation, aspects) in &mut self.relation_payload.relations {
            for (aspect, body) in aspects {
                for (field, definition) in &mut body.fields {
                    if matches!(definition.equality, EqualityIndex::Unindexed) {
                        continue;
                    }
                    definition.equality =
                        EqualityIndex::Installed(register(DerivedIndexDefinition {
                            index_id: DerivedIndexId(0),
                            name: format!("application-relation.{relation}.{aspect}.{field}"),
                            kind: DerivedIndexKind::RelationField {
                                field_locator: definition.locator.clone(),
                            },
                            branch_scoped: false,
                            unique_entity_kind: None,
                        })?);
                }
            }
        }
        Ok(())
    }

    pub fn relation_equality_index_ids(&self) -> impl Iterator<Item = DerivedIndexId> + '_ {
        self.relation_payload
            .relations
            .values()
            .flat_map(|aspects| aspects.values())
            .flat_map(|aspect| aspect.fields.values().filter_map(RelationField::index))
    }

    pub fn relation_field_locator(
        &self,
        relation: &str,
        aspect: &str,
        field: &str,
    ) -> Option<&AspectFieldLocator> {
        Some(
            &self
                .relation_payload
                .relations
                .get(relation)?
                .get(aspect)?
                .fields
                .get(field)?
                .locator,
        )
    }
    pub fn relation_aspect_contract(
        &self,
        relation: &str,
        aspect: &str,
    ) -> Option<&AspectContract> {
        Some(
            &self
                .relation_payload
                .relations
                .get(relation)?
                .get(aspect)?
                .contract,
        )
    }

    pub fn indexed_relation_field_contract_with_admission<E>(
        &self,
        field: (&str, &str, &str),
        admit: &mut impl FnMut(usize, &str) -> Result<(), E>,
    ) -> Result<Option<&AspectContract>, E> {
        self.relation_field_contract_with_admission(field, true, admit)
    }

    pub fn relation_field_contract_with_admission<E>(
        &self,
        (relation, aspect, field): (&str, &str, &str),
        indexed_only: bool,
        admit: &mut impl FnMut(usize, &str) -> Result<(), E>,
    ) -> Result<Option<&AspectContract>, E> {
        let relations = &self.relation_payload.relations;
        admit(relations.len(), relation)?;
        let Some(aspects) = relations.get(relation) else {
            return Ok(None);
        };
        admit(aspects.len(), aspect)?;
        let Some(aspect) = aspects.get(aspect) else {
            return Ok(None);
        };
        admit(aspect.fields.len(), field)?;
        Ok(aspect.fields.get(field).and_then(|field| {
            (!indexed_only || !matches!(field.equality, EqualityIndex::Unindexed))
                .then_some(&aspect.contract)
        }))
    }
}

impl RelationField {
    fn index(&self) -> Option<DerivedIndexId> {
        match self.equality {
            EqualityIndex::Installed(id) => Some(id),
            EqualityIndex::Unindexed | EqualityIndex::Declared => None,
        }
    }
}

mod court_doors_for_test;
