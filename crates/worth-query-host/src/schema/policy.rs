//! Declared branch policies lowered onto the spine: each gate becomes a
//! relational gate reading its entity's row and side aspects, its scope
//! and check translated exactly as an invariant's are; each approval rule
//! becomes the spine's approval rule, a field trigger naming the field's
//! position in the entity's row aspect. The spine decides gates on every
//! ref movement and quorums on every merge; the host only translates.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_authz::Bypass;
use worth_id::TableId;
use worth_query_decl::{
    ApprovalRule, ApprovalTrigger, BranchGateDecl, BranchPolicyDecl as DeclaredPolicy, EntityDecl,
    Landing, LandingMove, LoweredGate, ScopeSelect,
};
use worth_relational::{
    ApprovalDecl, ApprovalTouch, BranchPolicyDecl, GateDecl, GateLanding, InvariantRefusal,
    InvariantScope, OwnerEdge, RefMove, ScopedRow,
};

use super::rule::{refusal, stored};
use super::EntityLayout;
use crate::Error;

/// `policy` over the rows `layouts` store, its gates reading the entities
/// `entities` declares.
pub(super) fn lower_policy(
    policy: &DeclaredPolicy,
    entities: &[EntityDecl],
    layouts: &BTreeMap<TableId, EntityLayout>,
) -> Result<BranchPolicyDecl, Error> {
    let mut lowered = BranchPolicyDecl::new(policy.id());
    for gate in policy.gates() {
        let layout = layouts.get(&gate.table()).ok_or(Error::unsupported(
            gate.name(),
            "a gate is declared over a branch entity's rows",
        ))?;
        let entity =
            (entities.iter().find(|e| e.table() == gate.table())).ok_or(Error::Undeclared {
                name: gate.entity(),
            })?;
        lowered = lowered.gate(lower_gate(gate, gate.lower(entity)?, layout));
    }
    for rule in policy.approvals() {
        lowered = lowered.approval(lower_approval(rule, layouts)?);
    }
    Ok(lowered)
}

fn lower_gate(decl: &BranchGateDecl, gate: LoweredGate, layout: &EntityLayout) -> GateDecl {
    let mut reads = vec![layout.row];
    reads.extend(layout.sides.iter().map(|(_, aspect)| *aspect));
    let rows = Arc::new((layout.clone(), reads.clone()));
    let gate = Arc::new(gate);
    let checked = Arc::clone(&gate);
    let lowered = GateDecl::new(
        (decl.id(), layout.table),
        &reads,
        move |landing| prepare(&gate, landing),
        move |landing, scope, scoped| check(&checked, &rows, (landing, scope), scoped),
    );
    let lowered = match decl.bypass() {
        Some(ability) => lowered.bypassable_by(Bypass::By(ability)),
        None => lowered,
    };
    match layout.owner {
        Some(owner) => lowered.owned(OwnerEdge {
            relation: owner.relation,
            parent: owner.aspect,
        }),
        None => lowered,
    }
}

/// The movement as a declared gate reads it.
fn landing(landing: &GateLanding) -> Landing {
    Landing {
        target: landing.target,
        movement: match landing.movement {
            RefMove::Commit => LandingMove::Commit,
            RefMove::Merge => LandingMove::Merge,
            RefMove::FastForward => LandingMove::FastForward,
            RefMove::Rewind => LandingMove::Rewind,
        },
        source_head: landing.source_head,
        bases: landing.bases.clone(),
    }
}

fn prepare(gate: &LoweredGate, at: &GateLanding) -> Result<InvariantScope, InvariantRefusal> {
    Ok(match gate.prepare(&landing(at)).map_err(refusal)? {
        ScopeSelect::Row(entity) => InvariantScope::Row(entity),
        ScopeSelect::ChildrenOf(parent) => InvariantScope::ChildrenOf(parent),
        ScopeSelect::Partition(scope) => InvariantScope::Partition(scope),
        ScopeSelect::Table => InvariantScope::Table,
    })
}

fn check(
    gate: &LoweredGate,
    (layout, reads): &(EntityLayout, Vec<worth_id::SchemaAspectId>),
    (at, scope): (&GateLanding, InvariantScope),
    scoped: &[ScopedRow],
) -> Result<(), InvariantRefusal> {
    let select = match scope {
        InvariantScope::Row(entity) => ScopeSelect::Row(entity),
        InvariantScope::ChildrenOf(parent) => ScopeSelect::ChildrenOf(parent),
        InvariantScope::Partition(scope) => ScopeSelect::Partition(scope),
        InvariantScope::Table => ScopeSelect::Table,
    };
    let rows = (scoped.iter())
        .map(|row| stored(layout, reads, row))
        .collect::<Result<Vec<_>, Error>>()
        .map_err(|error| InvariantRefusal(error.to_string()))?;
    gate.check(&landing(at), select, &rows).map_err(refusal)
}

fn lower_approval(
    rule: &ApprovalRule,
    layouts: &BTreeMap<TableId, EntityLayout>,
) -> Result<ApprovalDecl, Error> {
    let touch = match rule.trigger() {
        ApprovalTrigger::Always => ApprovalTouch::Always,
        ApprovalTrigger::TouchedEntity(table) => ApprovalTouch::Table(table),
        ApprovalTrigger::TouchedScope(scope) => ApprovalTouch::Scope(scope),
        ApprovalTrigger::TouchedOpenField { table, field } => {
            let layout = layouts.get(&table).ok_or(Error::unsupported(
                rule.name(),
                "a field trigger names a branch entity's field",
            ))?;
            // A counter (or any field kept in its own side aspect) changes
            // there, as that aspect's one field; every other field is the
            // row aspect's field at its declared position.
            match layout.side_of(usize::from(field)) {
                Some(side) => ApprovalTouch::Field {
                    aspect: side,
                    field: 0,
                },
                None => ApprovalTouch::Field {
                    aspect: layout.row,
                    field: u32::from(field),
                },
            }
        }
    };
    Ok(ApprovalDecl::new(rule.id(), touch, rule.quorum()).bypassable_by(rule.bypass()))
}
