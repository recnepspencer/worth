//! Program assembly, part three: authority and lineage. Every query states
//! who may run it, every domain ability a declaration (or a capability
//! field) names is declared, a relation linking by a target ability
//! declares no law reaching past the link, and naming schemes name
//! declared rows with unambiguous split rules.

use std::collections::BTreeSet;

use worth_authz::{Ability, FieldPolicy, Rights};
use worth_value::{DeleteRule, GraphLaw};

use super::assemble::Catalog;
use crate::decl::{check_ability_sets, check_branch_rules};
use crate::names::check_name;
use crate::{
    decl::QueryAuthority, decl::RelationDecl, naming::NamingSchemeDecl, row::FieldDecl, Error,
};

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
        check_target_ability(catalog, relation, declared)?;
    }
    for action in parts.actions {
        let required = action.required_ability().map(|a| Rights::NONE.with(a));
        require_declared(action.name(), declared, required.unwrap_or(Rights::NONE))?;
    }
    for scheme in &catalog.naming {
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

/// A relation linking by a target ability declares it and no law that
/// reaches past the link: a symmetric edge writes the target's own half, a
/// cascade deletes sources the target's deleter may not see, an owning
/// edge deletes the targets with their owner, an identified edge is a row
/// of its own, and a co-disclosure class's rows are written and disclosed
/// with their owner.
fn check_target_ability(
    catalog: &Catalog<'_>,
    relation: &RelationDecl,
    declared: Rights,
) -> Result<(), Error> {
    let Some(ability) = relation.target_ability() else {
        return Ok(());
    };
    require_declared(relation.name(), declared, Rights::NONE.with(ability))?;
    let classed = |name: &'static str| {
        let entity = catalog.entity(relation.name(), name)?;
        Ok::<_, Error>(catalog.in_disclosure_class(entity))
    };
    let fields = catalog
        .entity(relation.name(), relation.from())?
        .field_decls();
    let target_owner = fields
        .iter()
        .filter_map(|field| field.pick()?.2)
        .any(|index| {
            fields
                .get(index)
                .and_then(crate::row::FieldDecl::linked_relation)
                == Some(relation.name())
        });
    let refused = if relation.has(GraphLaw::Symmetric) {
        "a symmetric relation writes both ends' halves; target_ability links one way"
    } else if relation.on_delete() == DeleteRule::Cascade {
        "on_delete = cascade would delete sources the target's deleter may not see; use detach or block with target_ability"
    } else if relation.has(GraphLaw::Owned) {
        "an owning relation deletes its targets with their owner; target_ability links rows it does not own"
    } else if relation.is_identifiable() {
        "an identifiable relation's edge is a row of its own; target_ability links anonymous edges"
    } else if !target_owner && (classed(relation.from())? || classed(relation.to())?) {
        "a co-disclosure class's rows are written and disclosed with their owner; target_ability links rows outside classes"
    } else {
        return Ok(());
    };
    Err(Error::invalid(relation.name(), refused))
}

fn check_scheme(catalog: &Catalog<'_>, scheme: &NamingSchemeDecl) -> Result<(), Error> {
    let name = scheme.name();
    check_name(scheme.role_namespace())?;
    catalog.entity(name, scheme.entity())?;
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
    Ok(())
}
