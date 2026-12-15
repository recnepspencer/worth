//! Declared branch policies lowered onto the spine: each gate becomes a
//! relational gate reading its entity's field aspects, its scope and check
//! translated exactly as an invariant's are, each row with how it stood
//! before the movement and the movement with the principal making it; each approval rule becomes
//! the spine's approval rule, a field trigger naming the field's aspect. The spine decides gates on every
//! ref movement and quorums on every merge; the host only translates.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_authz::Bypass;
use worth_id::TableId;
use worth_query_decl::{
    ApprovalRule, ApprovalTrigger, BranchGateDecl, BranchPolicyDecl as DeclaredPolicy, EntityDecl,
    Landing, LandingMove, LoweredGate, Principal, Prior, StoredRow,
};
use worth_relational::{
    ApprovalDecl, ApprovalTouch, BranchPolicyDecl, GateDecl, GateLanding, GateRefusal,
    InvariantRefusal, InvariantScope, OwnerEdge, RefMove, RowBefore, ScopedRow,
};

use super::rule::{declared_scope, refusal, spine_scope, stored};
use super::EntityLayout;
use crate::Error;

/// `policy` over the rows `layouts` store, its gates reading the entities
/// `entities` declares.
pub(super) fn lower_policy(
    policy: &DeclaredPolicy,
    entities: &[EntityDecl],
    layouts: &BTreeMap<TableId, EntityLayout>,
    indexes: &BTreeMap<&'static str, super::LoweredIndex>,
    kinds: &BTreeMap<&'static str, u32>,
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
        lowered = lowered.gate(lower_gate(
            gate,
            gate.lower(entity)?,
            layout,
            Lookups {
                indexes: indexes.clone(),
                kinds: kinds.clone(),
            },
        ));
    }
    for rule in policy.approvals() {
        lowered = lowered.approval(lower_approval(rule, entities, layouts)?);
    }
    Ok(lowered)
}

fn lower_gate(
    decl: &BranchGateDecl,
    gate: LoweredGate,
    layout: &EntityLayout,
    lookups: Lookups,
) -> GateDecl {
    let reads = layout.field_aspects();
    let rows = Arc::new(layout.clone());
    let gate = Arc::new(gate);
    let checked = Arc::clone(&gate);
    let lowered = GateDecl::new(
        (decl.id(), layout.table),
        &reads,
        move |landing| prepare(&gate, landing),
        move |landing, scope, scoped, reads| {
            check(&checked, &rows, (landing, scope), scoped, &lookups, reads)
        },
    )
    .reasons(decl.reasons());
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
            RefMove::Revert => LandingMove::Revert,
        },
        actor: landing.actor.map(Principal::new),
        source_head: landing.source_head,
        bases: landing.bases.clone(),
    }
}

fn prepare(gate: &LoweredGate, at: &GateLanding) -> Result<InvariantScope, InvariantRefusal> {
    Ok(spine_scope(gate.prepare(&landing(at)).map_err(refusal)?))
}

struct Lookups {
    indexes: BTreeMap<&'static str, super::LoweredIndex>,
    kinds: BTreeMap<&'static str, u32>,
}

fn unsupported(name: &str) -> worth_query_decl::Error {
    worth_query_decl::Error::InvalidDeclaration {
        item: name.into(),
        reason: "unsupported gate lookup".into(),
    }
}

fn check(
    gate: &LoweredGate,
    layout: &EntityLayout,
    (at, scope): (&GateLanding, InvariantScope),
    scoped: &[ScopedRow],
    lookups: &Lookups,
    reads: Option<worth_relational::GateReads<'_>>,
) -> Result<(), GateRefusal> {
    let rows = (scoped.iter())
        .map(|row| gated(layout, row))
        .collect::<Result<Vec<_>, Error>>()
        .map_err(|_| GateRefusal(None))?;
    let select = declared_scope(scope);
    let invalid_probe = std::cell::Cell::new(false);
    let probe = |name: &'static str, owner, query: &worth_query_decl::IndexProbe| {
        let read = reads.as_ref().ok_or_else(|| unsupported(name))?;
        let invalid = || {
            invalid_probe.set(true);
            unsupported(name)
        };
        let index = lookups
            .indexes
            .get(name)
            .filter(|i| i.table == layout.table)
            .ok_or_else(invalid)?;
        let predicate = super::Predicate::new(name, index.plan, query).map_err(|_| invalid())?;
        let found = (read.probe)(predicate.aspect, owner, predicate.query.clone())
            .ok_or_else(|| unsupported(name))?;
        let mut hits = Vec::new();
        for row in found {
            let hit = stored(layout, &row).map_err(|_| unsupported(name))?;
            if predicate.matches(|i| hit.values().get(i)?.as_ref()) {
                hits.push(hit);
            }
        }
        Ok(hits)
    };
    let before = |name: &'static str, id, direction| {
        let read = reads.as_ref().ok_or_else(|| unsupported(name))?;
        let kind = lookups.kinds.get(name).ok_or_else(|| unsupported(name))?;
        let direction = match direction {
            worth_query_decl::FollowDirection::Sources => worth_relational::WalkDirection::In,
            worth_query_decl::FollowDirection::Targets => worth_relational::WalkDirection::Out,
        };
        (read.before)(*kind, id, direction).ok_or_else(|| unsupported(name))
    };
    let readers = reads.as_ref().map(|_| worth_query_decl::GateReads {
        probe: &probe,
        before: &before,
    });
    let decision = gate.check(&landing(at), select, &rows, readers);
    if invalid_probe.get() {
        return Err(GateRefusal(None));
    }
    decision.map_err(|violation| GateRefusal(violation.reason()))
}

/// One row of a gate's scope with how it stood before the movement, or
/// as it stood alone when the movement deleted it.
fn gated(layout: &EntityLayout, row: &ScopedRow) -> Result<StoredRow, Error> {
    let prior = match &row.before {
        None => Prior::Unread,
        Some(RowBefore::Unchanged) => Prior::Unchanged,
        Some(RowBefore::Absent) => Prior::Absent,
        Some(RowBefore::Stood { scope, aspects }) => {
            let stood = ScopedRow {
                entity: row.entity,
                scope: *scope,
                aspects: aspects.clone(),
                neighbors: Vec::new(),
                before: None,
                deleted: false,
            };
            let stood = stored(layout, &stood)?;
            if row.deleted {
                return Ok(StoredRow::deleted(stood));
            }
            Prior::Stood(Box::new(stood))
        }
    };
    Ok(stored(layout, row)?.with_prior(prior))
}

/// `rule` over the rows `layouts` store, its trigger naming an entity
/// exactly as `entities` declares it.
pub(super) fn lower_approval(
    rule: &ApprovalRule,
    entities: &[EntityDecl],
    layouts: &BTreeMap<TableId, EntityLayout>,
) -> Result<ApprovalDecl, Error> {
    let declared = |entity: EntityDecl| match entities.contains(&entity) {
        true => Ok(entity.table()),
        false => Err(Error::unsupported(
            rule.name(),
            "the trigger names an entity declared otherwise than the program declares it",
        )),
    };
    let touch = match rule.trigger() {
        ApprovalTrigger::Always => ApprovalTouch::Always,
        ApprovalTrigger::TouchedEntity(entity) => ApprovalTouch::Table(declared(entity)?),
        ApprovalTrigger::TouchedScope(scope) => ApprovalTouch::Scope(scope),
        ApprovalTrigger::TouchedOpenField { entity, field } => {
            let layout = layouts.get(&declared(entity)?).ok_or(Error::unsupported(
                rule.name(),
                "a field trigger names a branch entity's field",
            ))?;
            // Every field changes in its own aspect: its whole cell.
            ApprovalTouch::Aspect(layout.aspect_of(usize::from(field))?)
        }
    };
    Ok(ApprovalDecl::new(rule.id(), touch, rule.quorum()).bypassable_by(rule.bypass()))
}
