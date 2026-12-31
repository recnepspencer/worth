//! Declared branch policies lowered onto the spine: each gate becomes a
//! relational gate reading its entity's field aspects, its scope and check
//! translated exactly as an invariant's are, each row with how it stood
//! before the movement and the movement with the principal making it
//! and the refs it publishes, and with the public projections of the rows
//! it follows; each approval rule becomes
//! the spine's approval rule, a field trigger naming the field's aspect. The spine decides gates on every
//! ref movement and quorums on every merge; the host only translates.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_authz::Bypass;
use worth_id::TableId;
use worth_query_decl::lowering::{
    ApprovalRule, ApprovalTrigger, BranchGateDecl, BranchPolicyDecl as DeclaredPolicy, EntityDecl,
};
use worth_query_decl::{lowering::LoweredGate, Landing, Principal};
use worth_relational::{
    ApprovalDecl, ApprovalTouch, BranchPolicyDecl, GateDecl, GateLanding, GateRefusal,
    InvariantRefusal, InvariantScope, OwnerEdge, ScopedRow,
};

use super::follows::Reading;
use super::lookups::Lookups;
use super::rule::refusal;
use super::EntityLayout;
use crate::Error;

/// `policy` over the rows `layouts` store, its gates reading the entities
/// `entities` declares.
pub(super) fn lower_policy(
    policy: &DeclaredPolicy,
    program: &worth_query_decl::ProgramDecl,
    layouts: &BTreeMap<TableId, EntityLayout>,
    lookups: &Arc<Lookups>,
) -> Result<BranchPolicyDecl, Error> {
    let mut lowered = BranchPolicyDecl::new(policy.id());
    if policy.requires_fresh_auth() {
        lowered = lowered.require_fresh_auth();
    }
    for gate in policy.gates() {
        let Some(subject) = gate.subject() else {
            let fields = program
                .reference_fields(gate.name())
                .ok_or(Error::Undeclared { name: gate.name() })?;
            let mut obligations = Vec::with_capacity(fields.len());
            for &(table, index) in fields {
                let layout = layouts
                    .get(&table)
                    .ok_or(Error::Undeclared { name: gate.name() })?;
                let (slot, policy, _) = layout
                    .fields
                    .get(index)
                    .and_then(|f| f.pick())
                    .ok_or(Error::Undeclared { name: gate.name() })?;
                obligations.push(worth_relational::StandingField {
                    table,
                    source: layout.aspect_of(index)?,
                    standing: layout.aspect_of(slot)?,
                    owner: match layout.class {
                        Some(super::ClassSide::Child { owner, .. }) => Some(owner),
                        _ => None,
                    },
                    clear: policy == worth_query_decl::lowering::OnBroken::Clear,
                });
            }
            lowered = lowered.reference_gate(gate.id(), obligations);
            continue;
        };
        let layout = layouts.get(&subject.table()).ok_or(Error::unsupported(
            gate.name(),
            "a gate is declared over a branch entity's rows",
        ))?;
        let admitted = program
            .gate(policy.name(), gate.name())
            .ok_or(Error::Undeclared { name: gate.name() })?;
        lowered = lowered.gate(lower_gate(
            gate,
            admitted.clone(),
            (layout, layouts),
            Arc::clone(lookups),
        )?);
    }
    for rule in policy.approvals() {
        lowered = lowered.approval(lower_approval(rule, program.parts().entities, layouts)?);
    }
    Ok(lowered)
}

fn lower_gate(
    decl: &BranchGateDecl,
    gate: LoweredGate,
    (layout, layouts): (&EntityLayout, &BTreeMap<TableId, EntityLayout>),
    lookups: Arc<Lookups>,
) -> Result<GateDecl, Error> {
    let reads = layout.field_aspects();
    let (reading, follows) = Reading::lower(
        (decl.name(), layout),
        &decl.follows(),
        (&lookups.kinds, layouts),
        true,
    )?;
    let gate = Arc::new(gate);
    let (name, checked) = (decl.name(), Arc::clone(&gate));
    let lowered = GateDecl::new(
        (decl.id(), layout.table),
        &reads,
        move |landing| prepare(&gate, landing),
        move |landing, scope, scoped, reads| {
            check(
                (name, &checked),
                &reading,
                (landing, scope),
                scoped,
                &lookups,
                reads,
            )
        },
    )
    .reasons(decl.reasons());
    let lowered = if decl.is_current() {
        lowered.current()
    } else {
        lowered
    };
    let lowered = follows.into_iter().fold(lowered, GateDecl::follows);
    let lowered = match decl.bypass() {
        Some(ability) => lowered.bypassable_by(Bypass::By(ability)),
        None => lowered,
    };
    Ok(match layout.owner {
        Some(owner) => lowered.owned(OwnerEdge {
            relation: owner.relation,
            parent: owner.aspect,
        }),
        None => lowered,
    })
}

/// The movement as a declared gate reads it.
fn landing(landing: &GateLanding) -> Landing {
    Landing {
        target: landing.target,
        now: landing.now,
        movement: landing.movement,
        actor: landing.actor.map(Principal::admitted),
        source_head: landing.source_head,
        bases: landing.bases.clone(),
        edits: landing.edits.clone(),
    }
}

fn prepare(gate: &LoweredGate, at: &GateLanding) -> Result<InvariantScope, InvariantRefusal> {
    gate.prepare(&landing(at)).map_err(refusal)
}

fn check(
    (name, gate): (&'static str, &LoweredGate),
    reading: &Reading,
    (at, scope): (&GateLanding, InvariantScope),
    scoped: &[ScopedRow],
    lookups: &Lookups,
    reads: worth_relational::CheckReads<'_>,
) -> Result<(), GateRefusal> {
    let rows = (scoped.iter())
        .map(|row| reading.subject(row))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| GateRefusal::default())?;
    let select = scope;
    lookups
        .decide((name, &reading.layout), reads, |readers| {
            gate.check(&landing(at), select, &rows, readers)
        })
        .ok_or(GateRefusal::default())?
        .map_err(|violation| GateRefusal {
            reason: violation.reason(),
            subject: violation.subject(),
            read_failed: violation.read_failed(),
        })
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

impl super::Lowered {
    pub fn approval(
        &self,
        rule: &worth_query_decl::lowering::ApprovalRule,
        entities: &[worth_query_decl::lowering::EntityDecl],
    ) -> Result<worth_relational::ApprovalDecl, Error> {
        lower_approval(rule, entities, &self.layouts)
    }
}
