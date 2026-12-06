use crate::authentication::{
    WorthQueryExternalPrincipalIdentity, WorthQueryPrincipalMappingStatus,
};
use crate::portable_identity::WorthQueryPortableType;
use worth_foundational::facade::ScalarAspectType;

use super::super::ApplicationSchemaMember;
use super::ClosureIndex;

enum PrincipalBindingWritePosture {
    ReadOnly,
    Writable,
}

impl PrincipalBindingWritePosture {
    const fn matches(&self, writable: bool) -> bool {
        match self {
            Self::ReadOnly => !writable,
            Self::Writable => writable,
        }
    }
}

enum PrincipalBindingEqualityPosture {
    Required,
    Unconstrained,
}

impl PrincipalBindingEqualityPosture {
    const fn admits(&self, equality_queryable: bool) -> bool {
        match self {
            Self::Required => equality_queryable,
            Self::Unconstrained => true,
        }
    }
}

struct PrincipalBindingFieldRequirement<'a> {
    entity: &'a str,
    aspect: &'a str,
    field: &'a str,
    scalar_family: ScalarAspectType,
    value_type: &'a str,
    write: PrincipalBindingWritePosture,
    equality: PrincipalBindingEqualityPosture,
}

struct PrincipalBindingRelationRequirement<'a> {
    relation: &'a str,
    from: &'a str,
    to: &'a str,
}

struct PrincipalBindingClosureRequirements<'a> {
    global_subject: bool,
    mapping_identity: PrincipalBindingFieldRequirement<'a>,
    mapping_status: PrincipalBindingFieldRequirement<'a>,
    target: PrincipalBindingRelationRequirement<'a>,
    principal_identity: PrincipalBindingFieldRequirement<'a>,
}

impl ClosureIndex<'_> {
    pub(super) fn principal_binding_dependencies_exist(
        &self,
        member: &ApplicationSchemaMember,
    ) -> bool {
        let ApplicationSchemaMember::PrincipalBinding {
            global_source,
            mapping_entity,
            identity_aspect,
            identity_field,
            status_aspect,
            status_field,
            target_relation,
            principal_entity,
            principal_identity_aspect,
            principal_identity_field,
            principal_identity_scalar_family,
            principal_identity_value_type,
            ..
        } = member
        else {
            return false;
        };
        let identity_type = WorthQueryExternalPrincipalIdentity::PORTABLE_TYPE_IDENTITY;
        let status_type = WorthQueryPrincipalMappingStatus::PORTABLE_TYPE_IDENTITY;
        let requirements = PrincipalBindingClosureRequirements {
            global_subject: global_source.is_some(),
            mapping_identity: PrincipalBindingFieldRequirement {
                entity: mapping_entity,
                aspect: identity_aspect,
                field: identity_field,
                scalar_family: ScalarAspectType::String,
                value_type: identity_type.as_str(),
                write: PrincipalBindingWritePosture::ReadOnly,
                equality: PrincipalBindingEqualityPosture::Required,
            },
            mapping_status: PrincipalBindingFieldRequirement {
                entity: mapping_entity,
                aspect: status_aspect,
                field: status_field,
                scalar_family: ScalarAspectType::Bool,
                value_type: status_type.as_str(),
                write: PrincipalBindingWritePosture::Writable,
                equality: PrincipalBindingEqualityPosture::Unconstrained,
            },
            target: PrincipalBindingRelationRequirement {
                relation: target_relation,
                from: mapping_entity,
                to: principal_entity,
            },
            principal_identity: PrincipalBindingFieldRequirement {
                entity: principal_entity,
                aspect: principal_identity_aspect,
                field: principal_identity_field,
                scalar_family: *principal_identity_scalar_family,
                value_type: principal_identity_value_type,
                write: PrincipalBindingWritePosture::ReadOnly,
                equality: PrincipalBindingEqualityPosture::Required,
            },
        };
        let principal = self
            .entities
            .contains(requirements.principal_identity.entity)
            && self.principal_binding_field_matches(&requirements.principal_identity);
        if !principal || requirements.global_subject {
            return principal;
        }
        self.entities.contains(requirements.mapping_identity.entity)
            && self.principal_binding_field_matches(&requirements.mapping_identity)
            && self.principal_binding_field_matches(&requirements.mapping_status)
            && self.relations.contains(&(
                requirements.target.relation,
                requirements.target.from,
                requirements.target.to,
            ))
    }

    fn principal_binding_field_matches(
        &self,
        requirement: &PrincipalBindingFieldRequirement<'_>,
    ) -> bool {
        self.members.iter().any(|member| {
            matches!(
                member,
                ApplicationSchemaMember::Field {
                    entity,
                    aspect,
                    field,
                    scalar_family,
                    value_type,
                    writable,
                    equality_queryable,
                    ..
                } if entity == requirement.entity
                    && aspect == requirement.aspect
                    && field == requirement.field
                    && *scalar_family == requirement.scalar_family
                    && value_type == requirement.value_type
                    && requirement.write.matches(*writable)
                    && requirement.equality.admits(*equality_queryable)
            )
        })
    }
}
