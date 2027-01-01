//! Program assembly, part four: branch policies and manual fields. Every
//! policy a branch rule names is declared; every gate reads a declared
//! entity, its expression admits, and its bypass ability is declared;
//! every approval rule's trigger names a declared entity — an open field
//! of it, for a field trigger, so whether a merge needs approval never
//! turns on a value its approvers may not see — and every ability its
//! quorum or bypass names is declared. Gate and rule names are unique
//! within a policy, by digest too, as commits record them by digest. A
//! manual field's condition admits over its kind and its resolution
//! ability is declared. A branch rule under a policy with approvals forbids
//! direct writes, so nothing lands on the branch without gathering them.

use std::collections::{BTreeMap, BTreeSet};

use worth_authz::{Ability, Bypass, FieldPolicy, Rights};
use worth_value::MergeLaw;

use super::assemble::Catalog;
use super::follows::check_gate;
use super::governance::require_declared;
use crate::decl::ApprovalRule;
use crate::decl::ApprovalTrigger;
use crate::invariant::BranchPolicyDecl;
use crate::names::check_name;
use crate::{decl::EntityDecl, decl::ManualCondition, row::FieldDecl, Error};

/// Checks every policy, every branch rule's policy and every manual field.
pub(super) fn check_policies(
    catalog: &Catalog<'_>,
    declared: Rights,
    expressions: &mut super::assembled::Expressions,
) -> Result<(), Error> {
    let parts = catalog.parts;
    let mut names = BTreeSet::new();
    let mut ids = BTreeMap::new();
    for action in parts.actions {
        if let Some(rule) = action.approval_rule() {
            check_approval(catalog, declared, &rule)?;
            if let Some(review) = action.reviewing() {
                check_name(review.name())?;
                if !parts.producers.contains(review) {
                    return Err(Error::Undeclared {
                        by: action.name().to_owned(),
                        missing: review.name().to_owned(),
                        list: "producers",
                    });
                }
            }
        }
    }
    for policy in parts.policies {
        check_name(policy.name())?;
        if !names.insert(policy.name()) {
            return Err(Error::DuplicateName {
                name: policy.name().to_owned(),
            });
        }
        if let Some(first) = ids.insert(policy.id(), policy.name()) {
            return Err(Error::invalid(
                policy.name(),
                format!("the policy's name digest collides with `{first}`; rename one"),
            ));
        }
        check_policy(catalog, declared, policy, expressions)?;
    }
    for rule in parts.branches {
        if let Some(policy) = rule.policy_name()
            && !names.contains(policy)
        {
            return Err(Error::Undeclared {
                by: format!("{:?}", rule.pattern()),
                missing: policy.to_owned(),
                list: "policies",
            });
        }
        // Approvals bind merges. A branch that also admits direct writes
        // would let a commit, replay, adoption or undo land without them.
        let named =
            (parts.policies.iter()).find(|policy| Some(policy.name()) == rule.policy_name());
        if let Some(policy) = named
            && !policy.approvals().is_empty()
            && !rule.protection().forbids_direct_writes()
        {
            return Err(Error::invalid(
                policy.name(),
                format!(
                    "the policy asks for approvals, which only a merge gathers; {:?} must also forbid direct writes",
                    rule.pattern()
                ),
            ));
        }
    }
    for entity in parts.entities {
        for (index, field) in entity.field_decls().iter().enumerate() {
            if let Some(condition) = check_manual(field, declared)? {
                expressions
                    .conditions
                    .insert((entity.name(), index), condition);
            }
        }
    }
    let others = (parts.records.iter().map(|r| r.field_decls()))
        .chain(parts.relations.iter().map(|r| r.field_decls()))
        .chain(parts.actions.iter().map(|a| a.field_decls()));
    for field in others.flatten() {
        if field.shape().merge() == MergeLaw::Manual {
            return Err(Error::invalid(
                field.name(),
                "manual merge is declared on entity fields, whose rows a merge decides",
            ));
        }
    }
    Ok(())
}

fn check_policy(
    catalog: &Catalog<'_>,
    declared: Rights,
    policy: &BranchPolicyDecl,
    expressions: &mut super::assembled::Expressions,
) -> Result<(), Error> {
    // Gates and rules share one record of bypasses, so one namespace.
    let mut names = BTreeSet::new();
    let mut ids = BTreeSet::new();
    let mut claim = |name: &'static str, id: u32| {
        check_name(name)?;
        if !names.insert(name) || !ids.insert(id) {
            return Err(Error::invalid(
                policy.name(),
                format!("`{name}` is declared twice, or collides by digest, in the policy"),
            ));
        }
        Ok(())
    };
    for gate in policy.gates() {
        claim(gate.name(), gate.id().get())?;
        let Some(subject) = gate.subject() else {
            if gate.bypass().is_some() {
                return Err(Error::invalid(
                    gate.name(),
                    "reference gates cannot be bypassed",
                ));
            }
            let mut fields = Vec::new();
            for entity in catalog.parts.entities {
                for (index, field) in entity.field_decls().iter().enumerate() {
                    if let Some((_, policy, _)) = field.pick()
                        && gate.reference_field.is_none_or(|(name, i)| {
                            name == entity.name() && usize::from(i) == index
                        })
                        && !matches!(policy, crate::row::OnBroken::Block(other) if other != gate.name())
                    {
                        fields.push((entity.table(), index));
                    }
                }
            }
            fields.sort_unstable();
            expressions.references.insert(gate.name(), fields);
            continue;
        };
        let entity = catalog.entity(gate.name(), subject.name())?;
        expressions
            .gates
            .insert((policy.name(), gate.name()), gate.lower(entity)?);
        check_gate(catalog, gate)?;
        let bypass = gate.bypass().map(Ability::Custom);
        require_declared(gate.name(), declared, rights(bypass))?;
    }
    for rule in policy.approvals() {
        claim(rule.name(), rule.id().get())?;
        check_approval(catalog, declared, rule)?;
    }
    Ok(())
}

fn check_approval(
    catalog: &Catalog<'_>,
    declared: Rights,
    rule: &ApprovalRule,
) -> Result<(), Error> {
    let bypass = match rule.bypass() {
        Bypass::Never => None,
        Bypass::By(ability) => Some(Ability::Custom(ability)),
    };
    require_declared(rule.name(), declared, rights(bypass))?;
    require_declared(rule.name(), declared, rule.quorum().abilities())?;
    match rule.trigger() {
        ApprovalTrigger::Always | ApprovalTrigger::TouchedScope(_) => Ok(()),
        ApprovalTrigger::TouchedEntity(entity) => {
            entity_of(catalog, rule.name(), &entity).map(drop)
        }
        ApprovalTrigger::TouchedOpenField { entity, field } => {
            let entity = entity_of(catalog, rule.name(), &entity)?;
            let declared = entity.field_decls().get(usize::from(field));
            match declared.map(|field| field.shape().policy()) {
                Some(FieldPolicy::Open) => Ok(()),
                Some(FieldPolicy::Sensitive | FieldPolicy::Secret | FieldPolicy::Capability(_)) => {
                    Err(Error::invalid(
                        rule.name(),
                        "an approval trigger reads only a field disclosed whenever its row is; whether a merge needs approval may not turn on a withheld value",
                    ))
                }
                None => Err(Error::invalid(rule.name(), "the trigger names no field of the entity")),
            }
        }
    }
}

/// The program's declaration of `entity`, refused unless it is exactly
/// `entity`: a same-named twin shares the table, never the declaration.
fn entity_of<'a>(
    catalog: &Catalog<'a>,
    by: &str,
    entity: &EntityDecl,
) -> Result<&'a EntityDecl, Error> {
    let declared = catalog.entity(by, entity.name())?;
    if declared != entity {
        return Err(Error::invalid(
            by,
            "the trigger names an entity declared otherwise than the program declares it",
        ));
    }
    Ok(declared)
}

/// The domain ability `ability` names, if it is one.
fn rights(ability: Option<Ability>) -> Rights {
    match ability {
        Some(ability @ Ability::Custom(_)) => Rights::NONE.with(ability),
        _ => Rights::NONE,
    }
}

fn check_manual(field: &FieldDecl, declared: Rights) -> Result<Option<ManualCondition>, Error> {
    let shape = field.shape();
    if shape.merge() != MergeLaw::Manual {
        return Ok(None);
    }
    if shape.is_secret() {
        return Err(Error::invalid(
            field.name(),
            "a sealed secret is never compared, so it cannot be merged manually",
        ));
    }
    let condition = if let Some(condition) = shape.manual_condition() {
        if field.identity().evolves() {
            return Err(Error::invalid(field.name(), "a manual condition reads stored bytes, which a field holding an evolving type does not keep in one layout"));
        }
        Some(ManualCondition::admit(
            field.name(),
            shape.kind(),
            condition,
        )?)
    } else {
        None
    };
    let resolver = shape.resolution_ability().map(Ability::Custom);
    require_declared(field.name(), declared, rights(resolver))?;
    Ok(condition)
}
