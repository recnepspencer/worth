//! The changed aspect, binding or field in a canonical kind registration.
use std::cmp::Ordering;
use worth_foundational::facade::{AspectShape, FieldDeclaration, StructAspectShape};
use worth_relational::facade::schema::{
    DeclaredAspectContractBinding, KindAspectContractDeclarations,
};

pub(super) fn difference(
    stored: &KindAspectContractDeclarations,
    installed: &KindAspectContractDeclarations,
) -> Option<String> {
    let KindAspectContractDeclarations {
        plan_revision,
        aspects,
        identity_declarations,
        merge_policy_declarations,
        exclusion_groups,
    } = stored;
    if let Some(difference) = first_difference(
        aspects,
        &installed.aspects,
        DeclaredAspectContractBinding::foundational_key,
    ) {
        return Some(aspect_difference(difference));
    }
    if identity_declarations != &installed.identity_declarations {
        Some("identity declarations differ between stored and installed registrations".to_owned())
    } else if merge_policy_declarations != &installed.merge_policy_declarations {
        Some("aspect merge policies differ between stored and installed registrations".to_owned())
    } else if exclusion_groups != &installed.exclusion_groups {
        Some("aspect exclusion groups differ between stored and installed registrations".to_owned())
    } else if plan_revision != &installed.plan_revision {
        Some(format!(
            "aspect plan revision {} stored, {} installed",
            plan_revision.0, installed.plan_revision.0
        ))
    } else {
        None
    }
}

fn aspect_difference(difference: NamedDifference<'_, DeclaredAspectContractBinding>) -> String {
    match difference {
        NamedDifference::StoredOnly(stored) => format!(
            "aspect {} missing from installed registration (revision {} stored)",
            stored.contract.key().as_str(),
            stored.contract.revision().0
        ),
        NamedDifference::InstalledOnly(installed) => format!(
            "aspect {} missing from stored registration (revision {} installed)",
            installed.contract.key().as_str(),
            installed.contract.revision().0
        ),
        NamedDifference::Changed(stored, installed) => {
            let name = installed.contract.key().as_str();
            let old_revision = stored.contract.revision().0;
            let new_revision = installed.contract.revision().0;
            if old_revision != new_revision {
                format!("aspect {name} revision {old_revision} stored, {new_revision} installed")
            } else {
                let member = changed_aspect_member(stored, installed);
                format!("aspect {name} {member} (revision {old_revision} stored, {new_revision} installed)")
            }
        }
    }
}

fn changed_aspect_member(
    stored: &DeclaredAspectContractBinding,
    installed: &DeclaredAspectContractBinding,
) -> String {
    let stored_contract = &stored.contract;
    let installed_contract = &installed.contract;
    if stored.binding != installed.binding {
        format!(
            "binding {} stored, {} installed",
            stored.binding.canonical_name(),
            installed.binding.canonical_name()
        )
    } else if stored_contract.identity() != installed_contract.identity() {
        format!(
            "identity {} stored, {} installed",
            stored_contract.identity().0,
            installed_contract.identity().0
        )
    } else if stored_contract.shape() != installed_contract.shape() {
        shape_difference(stored_contract.shape(), installed_contract.shape())
    } else if stored_contract.masks() != installed_contract.masks() {
        "mask contract changed".to_owned()
    } else if stored_contract.absence() != installed_contract.absence() {
        format!(
            "absence law {:?} stored, {:?} installed",
            stored_contract.absence(),
            installed_contract.absence()
        )
    } else if stored_contract.equivalence() != installed_contract.equivalence() {
        "equivalence basis changed".to_owned()
    } else {
        // Key and revision are compared before reaching this function.
        "evolution policy changed".to_owned()
    }
}

fn shape_difference(stored: &AspectShape, installed: &AspectShape) -> String {
    match (stored, installed) {
        (AspectShape::Struct(stored), AspectShape::Struct(installed)) => {
            struct_field_difference(stored, installed)
                .unwrap_or_else(|| "struct shape changed".to_owned())
        }
        _ => "value shape changed".to_owned(),
    }
}

fn struct_field_difference(
    stored: &StructAspectShape,
    installed: &StructAspectShape,
) -> Option<String> {
    let difference = first_difference(stored.fields(), installed.fields(), FieldDeclaration::key)?;
    Some(match difference {
        NamedDifference::StoredOnly(field) => format!(
            "field {} missing from installed shape",
            field.key().as_str()
        ),
        NamedDifference::InstalledOnly(field) => {
            format!("field {} missing from stored shape", field.key().as_str())
        }
        NamedDifference::Changed(stored, installed) => {
            format!(
                "field {} {}",
                installed.key().as_str(),
                changed_field(stored, installed)
            )
        }
    })
}

fn changed_field(stored: &FieldDeclaration, installed: &FieldDeclaration) -> String {
    if stored.value_type() != installed.value_type() {
        format!(
            "type {:?} stored, {:?} installed",
            stored.value_type(),
            installed.value_type()
        )
    } else if stored.requirement() != installed.requirement() {
        format!(
            "requirement {:?} stored, {:?} installed",
            stored.requirement(),
            installed.requirement()
        )
    } else if stored.absence() != installed.absence() {
        format!(
            "absence law {:?} stored, {:?} installed",
            stored.absence(),
            installed.absence()
        )
    } else if stored.codec() != installed.codec() {
        "value codec changed".to_owned()
    } else {
        "evolution policy changed".to_owned()
    }
}

enum NamedDifference<'a, T> {
    StoredOnly(&'a T),
    InstalledOnly(&'a T),
    Changed(&'a T, &'a T),
}

/// Both registries canonicalize these slices by unique key.
fn first_difference<'a, T: Eq, Key: Ord>(
    stored: &'a [T],
    installed: &'a [T],
    key: fn(&T) -> &Key,
) -> Option<NamedDifference<'a, T>> {
    for (old, new) in stored.iter().zip(installed) {
        match key(old).cmp(key(new)) {
            Ordering::Less => return Some(NamedDifference::StoredOnly(old)),
            Ordering::Greater => return Some(NamedDifference::InstalledOnly(new)),
            Ordering::Equal if old != new => return Some(NamedDifference::Changed(old, new)),
            Ordering::Equal => {}
        }
    }
    if let Some(old) = stored.get(installed.len()) {
        return Some(NamedDifference::StoredOnly(old));
    }
    installed
        .get(stored.len())
        .map(NamedDifference::InstalledOnly)
}
