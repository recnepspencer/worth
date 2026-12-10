//! Program assembly, part three: authority and lineage. Every query states
//! who may run it, every domain ability a declaration (or a capability
//! field) names is declared,
//! conflict-of-interest and validity rules name real payload fields, and
//! naming schemes name declared rows with unambiguous split rules.

use std::collections::BTreeSet;

use worth_authz::{Ability, FieldPolicy, Rights};
use worth_value::ValueKind;

use super::assemble::Catalog;
use crate::decl::{check_ability_sets, check_branch_rules};
use crate::names::check_name;
use crate::{Error, FieldDecl, NamedKind, NamingSchemeDecl, QueryAuthority, RelationDecl};

/// Checks authority and naming, returning the declared domain abilities.
pub(super) fn check_governance(catalog: &Catalog<'_>) -> Result<Rights, Error> {
    let parts = catalog.parts;
    let declared = check_ability_sets(parts.abilities)?;
    check_branch_rules(parts.branches)?;
    for query in parts.queries {
        match query.authority() {
            None => {
                return Err(Error::invalid(
                    query.name(),
                    "a query declares who may run it: add `ability = Read` (or another ability, such as a WorthAbilities variant) or `public`; no read is authorized by omission",
                ))
            }
            Some(QueryAuthority::Requires(ability)) => {
                require_declared(query.name(), declared, Rights::NONE.with(ability))?
            }
            Some(QueryAuthority::Public) => {}
        }
    }
    let rows = (parts.entities.iter().map(|e| (e.name(), e.field_decls())))
        .chain(parts.records.iter().map(|r| (r.name(), r.field_decls())))
        .chain(parts.relations.iter().map(|r| (r.name(), r.field_decls())))
        .chain(parts.actions.iter().map(|a| (a.name(), a.field_decls())));
    for (name, fields) in rows {
        require_declared(name, declared, capabilities(fields))?;
    }
    for relation in parts.relations {
        require_declared(relation.name(), declared, relation.denied_rights())?;
        check_validity(relation)?;
    }
    for scheme in parts.naming {
        check_scheme(catalog, scheme)?;
    }
    Ok(declared)
}

/// The domain abilities that gate capability fields among `fields`.
fn capabilities(fields: &[FieldDecl]) -> Rights {
    fields
        .iter()
        .filter_map(|field| match field.shape().policy() {
            FieldPolicy::Capability(gate) => Some(Ability::Custom(gate)),
            FieldPolicy::Open | FieldPolicy::Sensitive | FieldPolicy::Secret => None,
        })
        .fold(Rights::NONE, Rights::with)
}

/// Refuses a domain ability in `used` that no declared ability set holds.
pub(super) fn require_declared(by: &str, declared: Rights, used: Rights) -> Result<(), Error> {
    match used
        .without(declared)
        .iter()
        .find(|ability| matches!(ability, Ability::Custom(_)))
    {
        None => Ok(()),
        Some(missing) => Err(Error::Undeclared {
            by: by.to_owned(),
            missing: missing.to_string(),
            list: "abilities",
        }),
    }
}

fn check_validity(relation: &RelationDecl) -> Result<(), Error> {
    let (valid_from, expires_at) = relation.validity_fields();
    if valid_from.is_some() && valid_from == expires_at {
        return Err(Error::invalid(
            relation.name(),
            "valid_from and expires_at name the same field; a validity window needs two",
        ));
    }
    for index in [valid_from, expires_at].into_iter().flatten() {
        let field = relation
            .field_decls()
            .get(usize::from(index))
            .ok_or_else(|| {
                Error::invalid(
                    relation.name(),
                    "a validity bound names an undeclared field",
                )
            })?;
        let shape = field.shape();
        if shape.kind() != ValueKind::Timestamp || shape.policy() == FieldPolicy::Secret {
            return Err(Error::invalid(
                relation.name(),
                format!(
                    "validity bound `{}` is not a Timestamp payload field; edges are valid between two declared instants",
                    field.name()
                ),
            ));
        }
    }
    Ok(())
}

fn check_scheme(catalog: &Catalog<'_>, scheme: &NamingSchemeDecl) -> Result<(), Error> {
    let name = scheme.name();
    check_name(scheme.role_namespace())?;
    let relation = |relation: &'static str| {
        let declared = catalog.parts.relations.iter().any(|r| r.name() == relation);
        if declared {
            return Ok(());
        }
        Err(Error::Undeclared {
            by: name.to_owned(),
            missing: relation.to_owned(),
            list: "relations",
        })
    };
    let group = match scheme.kind() {
        NamedKind::Entity(entity) => catalog.entity(name, entity).map(|_| false)?,
        NamedKind::Relation(target) => relation(target).map(|()| false)?,
        NamedKind::Group { relation: target } => relation(target).map(|()| true)?,
    };
    if scheme.role_tags().is_empty() {
        return Err(Error::invalid(
            name,
            format!(
                "`{}` declares no role; a name plays at least one",
                scheme.role_namespace()
            ),
        ));
    }
    let mut split = BTreeSet::new();
    for rule in scheme.split_rules() {
        check_name(rule.discriminator().namespace())?;
        if !scheme
            .role_tags()
            .iter()
            .any(|&(tag, _)| tag == rule.role())
        {
            return Err(Error::invalid(
                name,
                format!(
                    "a split rule names role tag {}, which `{}` does not declare",
                    rule.role(),
                    scheme.role_namespace()
                ),
            ));
        }
        if !split.insert(rule.role()) {
            return Err(Error::invalid(
                name,
                format!("role tag {} has two split discriminators; siblings of one role are told apart one way", rule.role()),
            ));
        }
    }
    let continuity = scheme.continuity_rules();
    let distinct: BTreeSet<_> = continuity.iter().collect();
    if distinct.len() != continuity.len() {
        return Err(Error::invalid(name, "a continuity rule is listed twice"));
    }
    match (group, continuity.is_empty()) {
        (true, true) => Err(Error::invalid(
            name,
            "a group has no row of its own: declare `continuity(anchor, boundary, producer_role)` (any order, at least one) so its name has a successor",
        )),
        (false, false) => Err(Error::invalid(
            name,
            "continuity rules decide which group keeps its name; an entity or relation name continues with its row, so remove `continuity`",
        )),
        _ => Ok(()),
    }
}
