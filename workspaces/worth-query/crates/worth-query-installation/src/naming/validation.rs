use std::collections::{BTreeMap, BTreeSet};

use worth_foundational::Sha256Digest;
use worth_query_declaration::facade::application_naming::{
    validate_discriminator_identity, validate_role_name, validate_scheme_identifier,
    ApplicationNameSchemeDenial, ErasedApplicationNameScheme,
};

use super::{InstalledNameRoleLayout, InstalledNameSchemeLayout};

const INSTALLED_NAME_SCHEME_DOMAIN: &[u8] = b"worth.query.installed-name-scheme-layout.v1\0";

pub(super) fn validate_and_lower_scheme(
    scheme: &ErasedApplicationNameScheme,
) -> Result<InstalledNameSchemeLayout, ApplicationNameSchemeDenial> {
    let scheme_id = scheme.scheme_id();
    validate_scheme_identifier(scheme_id)?;
    if !worth_foundational_identities::facade::is_valid_simple_identifier(scheme.subject_name()) {
        return Err(ApplicationNameSchemeDenial::InvalidSubjectName {
            scheme_id: scheme_id.to_owned(),
            subject_name: scheme.subject_name().to_owned(),
        });
    }
    if scheme.role_order().is_empty() {
        return Err(ApplicationNameSchemeDenial::EmptyRoleOrder {
            scheme_id: scheme_id.to_owned(),
        });
    }
    if scheme.split_capable() && scheme.split_discriminator_identity().is_none() {
        return Err(ApplicationNameSchemeDenial::MissingSplitDiscriminator {
            scheme_id: scheme_id.to_owned(),
        });
    }
    if scheme.structural_identity()
        && (!scheme.split_capable() || scheme.split_discriminator_identity().is_none())
    {
        return Err(ApplicationNameSchemeDenial::MissingSplitDiscriminator {
            scheme_id: scheme_id.to_owned(),
        });
    }
    if let Some(disc_id) = scheme.split_discriminator_identity() {
        validate_discriminator_identity(scheme_id, disc_id)?;
    }

    // 1. Validate role names and reject duplicate role entries as an explicit cycle.
    let mut role_positions = BTreeMap::<String, usize>::new();
    for (index, role) in scheme.role_order().iter().enumerate() {
        validate_role_name(scheme_id, role)?;
        if let Some(first_index) = role_positions.insert(role.clone(), index) {
            let cycle = scheme.role_order()[first_index..=index].to_vec();
            return Err(ApplicationNameSchemeDenial::CyclicRoleOrder {
                scheme_id: scheme_id.to_owned(),
                cycle,
            });
        }
    }

    let mut direct_deps = BTreeMap::<&str, BTreeSet<String>>::new();
    let mut cyclic_dependency = None;
    for dep in scheme.role_dependencies() {
        validate_role_name(scheme_id, dep.role())?;
        validate_role_name(scheme_id, dep.depends_on())?;
        if !role_positions.contains_key(dep.role())
            || !role_positions.contains_key(dep.depends_on())
        {
            return Err(ApplicationNameSchemeDenial::UndeclaredRoleDependency {
                scheme_id: scheme_id.to_owned(),
                role: dep.role().to_owned(),
                depends_on: dep.depends_on().to_owned(),
            });
        }
        let role_rank = role_positions[dep.role()];
        let prerequisite_rank = role_positions[dep.depends_on()];
        if prerequisite_rank >= role_rank {
            let edge = (role_rank, prerequisite_rank);
            cyclic_dependency = Some(cyclic_dependency.map_or(edge, |previous| edge.min(previous)));
        }
        direct_deps
            .entry(dep.role())
            .or_default()
            .insert(dep.depends_on().to_owned());
    }

    for referenced in scheme.discriminator_referenced_roles() {
        validate_role_name(scheme_id, referenced)?;
        if !role_positions.contains_key(referenced) {
            return Err(ApplicationNameSchemeDenial::UndeclaredRoleDependency {
                scheme_id: scheme_id.to_owned(),
                role: "<split_discriminator>".to_owned(),
                depends_on: referenced.clone(),
            });
        }
    }

    // The role order already forms a path through every role. A prerequisite
    // at or after its dependent closes a cycle along that declared path.
    if let Some((role_rank, prerequisite_rank)) = cyclic_dependency {
        let mut cycle = scheme.role_order()[role_rank..=prerequisite_rank].to_vec();
        cycle.push(scheme.role_order()[role_rank].clone());
        return Err(ApplicationNameSchemeDenial::CyclicRoleOrder {
            scheme_id: scheme_id.to_owned(),
            cycle,
        });
    }

    let mut roles = Vec::with_capacity(scheme.role_order().len());
    let mut role_ranks = BTreeMap::new();
    for (rank, role) in scheme.role_order().iter().enumerate() {
        let rank_u32 = u32::try_from(rank).expect("role count fits u32");
        role_ranks.insert(role.clone(), rank_u32);
        let depends_on = direct_deps
            .remove(role.as_str())
            .unwrap_or_default()
            .into_iter()
            .collect();
        roles.push(InstalledNameRoleLayout {
            role: role.clone(),
            topological_rank: rank_u32,
            depends_on,
        });
    }

    let mut discriminator_referenced_roles: Vec<String> = scheme
        .discriminator_referenced_roles()
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    discriminator_referenced_roles.sort();
    let layout_digest = compute_layout_digest(scheme, &roles, &discriminator_referenced_roles);
    Ok(InstalledNameSchemeLayout {
        scheme_id: scheme.scheme_id().to_owned(),
        subject_kind: scheme.subject_kind(),
        subject_name: scheme.subject_name().to_owned(),
        roles,
        role_ranks,
        split_capable: scheme.split_capable(),
        split_discriminator_identity: scheme.split_discriminator_identity().map(str::to_owned),
        discriminator_referenced_roles,
        require_authored_occurrence: scheme.require_authored_occurrence(),
        structural_identity: scheme.structural_identity(),
        layout_digest,
    })
}

fn compute_layout_digest(
    scheme: &ErasedApplicationNameScheme,
    roles: &[InstalledNameRoleLayout],
    discriminator_referenced_roles: &[String],
) -> [u8; 32] {
    let mut hasher = Sha256Digest::default();
    hasher.update(INSTALLED_NAME_SCHEME_DOMAIN);
    write_str(&mut hasher, scheme.scheme_id());
    write_str(&mut hasher, scheme.subject_kind().canonical_name());
    write_str(&mut hasher, scheme.subject_name());
    hasher.update(&[u8::from(scheme.split_capable())]);
    match scheme.split_discriminator_identity() {
        Some(id) => {
            hasher.update(&[1]);
            write_str(&mut hasher, id);
        }
        None => hasher.update(&[0]),
    }
    hasher.update(&(discriminator_referenced_roles.len() as u64).to_be_bytes());
    for role in discriminator_referenced_roles {
        write_str(&mut hasher, role);
    }
    hasher.update(&[u8::from(scheme.require_authored_occurrence())]);
    if scheme.structural_identity() {
        write_str(&mut hasher, "structural-identity");
    }
    hasher.update(&(roles.len() as u64).to_be_bytes());
    for role in roles {
        write_str(&mut hasher, role.role());
        hasher.update(&role.topological_rank().to_be_bytes());
        hasher.update(&(role.depends_on().len() as u64).to_be_bytes());
        for dep in role.depends_on() {
            write_str(&mut hasher, dep);
        }
    }
    hasher.finish()
}

fn write_str(hasher: &mut Sha256Digest, value: &str) {
    hasher.update(&(value.len() as u64).to_be_bytes());
    hasher.update(value.as_bytes());
}
