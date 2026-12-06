//! One branch-local grant subject keyed by its global principal identity.
use super::{
    invalid_member, required_kind, WorthQueryPrimaryGraphLayout, WorthQuerySchemaLayoutDenial,
};
use std::collections::BTreeMap;
use worth_query_installation::facade::{
    ApplicationSchemaMember, ErasedApplicationSchemaDeclaration,
};
use worth_relational::facade::identity::KindId;

#[derive(Debug)]
pub struct GlobalPrincipalSubjectLayout {
    pub global_binding: String,
    pub entity: String,
    pub kind: KindId,
    pub aspect: String,
    pub field: String,
}

pub(super) fn lower(
    schema: &ErasedApplicationSchemaDeclaration,
    kinds: &BTreeMap<String, KindId>,
) -> Result<BTreeMap<String, GlobalPrincipalSubjectLayout>, WorthQuerySchemaLayoutDenial> {
    schema.members().iter().filter_map(|member| {
        let ApplicationSchemaMember::PrincipalBinding {
            binding,
            global_source: Some(source),
            principal_entity,
            principal_identity_aspect,
            principal_identity_field,
            ..
        } = member else {
            return None;
        };
        let selected_key = schema.members().iter().any(|member| matches!(member,
            ApplicationSchemaMember::Field { entity, aspect, field, unique: true, writable: false, .. }
                if entity == principal_entity && aspect == principal_identity_aspect
                    && field == principal_identity_field
        ));
        let single_authority = schema.members().iter().filter(|member| matches!(member,
            ApplicationSchemaMember::PrincipalBinding { principal_entity: owner, .. }
                if owner == principal_entity
        )).count() == 1;
        Some((|| {
            if !selected_key || !single_authority {
                return Err(invalid_member(binding));
            }
            let kind = required_kind(kinds, principal_entity)?;
            Ok((binding.clone(), GlobalPrincipalSubjectLayout {
                global_binding: source.clone(),
                entity: principal_entity.clone(),
                kind,
                aspect: principal_identity_aspect.clone(),
                field: principal_identity_field.clone(),
            }))
        })())
    }).collect()
}

impl WorthQueryPrimaryGraphLayout {
    pub fn global_principal_subject(&self, name: &str) -> Option<&GlobalPrincipalSubjectLayout> {
        self.global_principal_subjects.get(name)
    }

    pub fn global_principal_subjects(
        &self,
    ) -> impl Iterator<Item = (&str, &GlobalPrincipalSubjectLayout)> {
        self.global_principal_subjects
            .iter()
            .map(|(name, layout)| (name.as_str(), layout))
    }
}
