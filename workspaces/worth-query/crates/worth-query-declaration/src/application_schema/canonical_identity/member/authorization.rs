use crate::application_schema::canonical_authorization_identity::append_authorization_path;
use crate::application_schema::canonical_basis::ApplicationSchemaCanonicalBasis;
use crate::application_schema::ApplicationSchemaMember;

pub(super) fn append_authorization_member(
    basis: &mut ApplicationSchemaCanonicalBasis,
    prefix: &str,
    member: &ApplicationSchemaMember,
) {
    match member {
        ApplicationSchemaMember::Policy { policy } => {
            basis.text(format!("{prefix}.kind"), "policy");
            basis.text(format!("{prefix}.policy"), policy);
        }
        ApplicationSchemaMember::Ability {
            ability,
            scope_entity,
        } => {
            basis.text(format!("{prefix}.kind"), "ability");
            basis.text(format!("{prefix}.ability"), ability);
            basis.text(format!("{prefix}.scope-entity"), scope_entity);
        }
        ApplicationSchemaMember::OperationPrincipalOnly { operation } => {
            basis.text(format!("{prefix}.kind"), "operation-principal-only");
            basis.text(format!("{prefix}.operation"), operation);
        }
        ApplicationSchemaMember::OperationReadingScopePath { operation, path } => {
            basis.text(format!("{prefix}.kind"), "operation-reading-scope-path");
            basis.text(format!("{prefix}.operation"), operation);
            let mut ordinal = 0;
            path.visit_canonical_parts(|part| {
                basis.text(format!("{prefix}.path[{ordinal}]"), part);
                ordinal += 1;
            });
        }
        ApplicationSchemaMember::OperationAbility {
            operation,
            ability,
            scope_entity,
        } => {
            basis.text(format!("{prefix}.kind"), "operation-ability");
            basis.text(format!("{prefix}.operation"), operation);
            basis.text(format!("{prefix}.ability"), ability);
            basis.text(format!("{prefix}.scope-entity"), scope_entity);
        }
        ApplicationSchemaMember::AbilityPolicy {
            ability,
            scope_entity,
            policy,
            paths,
        } => {
            basis.text(format!("{prefix}.kind"), "ability-policy");
            basis.text(format!("{prefix}.ability"), ability);
            basis.text(format!("{prefix}.scope-entity"), scope_entity);
            basis.text(format!("{prefix}.policy"), policy);
            basis.usize(format!("{prefix}.path-count"), paths.len());
            for (index, path) in paths.iter().enumerate() {
                append_authorization_path(basis, &format!("{prefix}.path[{index}]"), path);
            }
        }
        ApplicationSchemaMember::AbilityMaterialization {
            ability,
            index,
            max_pairs,
        } => {
            basis.text(format!("{prefix}.kind"), "ability-materialization");
            basis.text(format!("{prefix}.ability"), ability);
            basis.text(format!("{prefix}.index"), index);
            basis.u64(format!("{prefix}.max-pairs"), *max_pairs);
        }
        _ => unreachable!("authorization member router supplied another member family"),
    }
}
