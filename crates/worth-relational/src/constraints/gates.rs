//! Gate enforcement on a sealing draft or a movement's actual destination.
//! Sealing tracks reads for OCC. Publication checks again if time changed.
//! Both checks see prior images and followed public projections. Only a
//! refusal reproduced under disclosure can name a witness.

use std::collections::BTreeSet;

use worth_authz::{Bypass, GateId};
use worth_id::{EntityId, SchemaAspectId};

use super::followed::{self, Paths};
use super::moved::Moved;
use super::scoped::{load_scope, ScopeReading};
use crate::rows::{Draft, RowSpace};
use crate::schema::{
    BranchPolicyDecl, GateDecl, GateLanding, GateRefusal, InvariantScope, RowBefore, ScopedRow,
};
use crate::Error;

/// Home supplies the mover's fenced view of the inputs and candidate.
pub type GateDisclosure<'a> =
    dyn Fn(EntityId, &RowSpace, SchemaAspectId) -> Result<bool, Error> + 'a;

/// One unreadable row, independent of the number of inaccessible rows.
pub(crate) fn unreadable(branch: worth_id::BranchId) -> Error {
    worth_authz::Error::RowsOutOfReach {
        ability: worth_authz::Ability::Read,
        branch,
        unreachable: 1,
    }
    .into()
}

/// A visible row can still have withheld cells. Clear those cells in
/// both images. A failed required read cannot supply a public witness.
fn projected_rows(
    rows: Vec<ScopedRow>,
    reads: &[SchemaAspectId],
    disclose: &GateDisclosure<'_>,
    candidate: &RowSpace,
) -> Result<Vec<ScopedRow>, Error> {
    let mut visible = Vec::with_capacity(rows.len());
    for mut row in rows {
        if !disclose(row.entity, candidate, crate::rows::PRESENCE)? {
            continue;
        }
        for (index, &aspect) in reads.iter().enumerate() {
            if disclose(row.entity, candidate, aspect)? {
                continue;
            }
            if let Some(cell) = row.aspects.get_mut(index) {
                *cell = None;
            }
            if let Some(RowBefore::Stood { aspects, .. }) = &mut row.before
                && let Some(cell) = aspects.get_mut(index)
            {
                *cell = None;
            }
        }
        visible.push(row);
    }
    Ok(visible)
}

enum Decision {
    Pass,
    /// None blocks the movement without identifying the rule.
    Refused(Option<GateRefusal>),
}

/// A probe returns whole records. Filter membership (including nearest
/// keys) before selecting a hit, not after the index has chosen one.
fn disclosed_hit(
    gate: &GateDecl,
    disclose: &GateDisclosure<'_>,
    candidate: &RowSpace,
    id: EntityId,
    read: super::RuleRead<'_>,
) -> Result<bool, Error> {
    let fields = match read {
        super::RuleRead::Row(fields) => fields,
        super::RuleRead::Membership(_) => gate.reads(),
    };
    for &aspect in std::iter::once(&crate::rows::PRESENCE).chain(fields) {
        if !disclose(id, candidate, aspect)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Enforcement sees all rows. Only an independent decision on disclosed
/// rows can explain the refusal. A hidden refusal still blocks publication,
/// and so does a hidden row whose walk passes the follow budget: the budget
/// is an error only when a disclosed row passes it.
fn gate_holds(
    gate: &GateDecl,
    landing: &GateLanding,
    (draft, moved): (&mut Draft, &Moved),
    indexes: &mut super::RuleIndexes<'_>,
    (disclose, candidate): (Option<&GateDisclosure<'_>>, &RowSpace),
) -> Result<Decision, Error> {
    let Ok(scope) = gate.prepare(landing) else {
        return Ok(Decision::Refused(Some(GateRefusal::default())));
    };
    let mut rows = gate_scope(gate, scope, (draft, moved))?;
    let walked = followed::neighbors(paths(gate), draft, &mut rows, None);
    let over_budget = disclose.is_some() && matches!(walked, Err(Error::FollowBudget { .. }));
    if !over_budget {
        walked?;
    }
    let check = |draft: &mut Draft,
                 rows: &[ScopedRow],
                 indexes: &mut super::RuleIndexes<'_>,
                 access: &mut super::RuleAccess<'_>| {
        if scope == InvariantScope::Changed {
            indexes.decide(
                (gate.table(), gate.reads()),
                draft,
                (&moved.before, rows),
                access,
                |reads| gate.check(landing, scope, rows, reads),
            )
        } else {
            gate_verdict(gate, landing, (scope, rows), indexes.work)
        }
    };
    let decided = if over_budget {
        Err(GateRefusal::default())
    } else {
        let access = &mut super::RuleAccess {
            audience: None,
            disclose: &mut |_, _, _| Ok(true),
        };
        check(draft, &rows, indexes, access)?
    };
    let Err(private) = decided else {
        return Ok(Decision::Pass);
    };
    let Some(disclose) = disclose else {
        return Ok(Decision::Refused(
            private.subject.is_none().then_some(private),
        ));
    };
    let mut visible = projected_rows(rows, gate.reads(), disclose, candidate)?;
    if over_budget {
        followed::neighbors(paths(gate), draft, &mut visible, None)?;
    }
    // The rejected candidate cannot publish. Diagnostic reads need no
    // additional OCC predicates and must filter even nearest-key probes.
    let mut projected = super::RuleIndexes {
        fence: None,
        ..*indexes
    };
    let shown = check(
        draft,
        &visible,
        &mut projected,
        &mut super::RuleAccess {
            audience: None,
            disclose: &mut |_, id, read| disclosed_hit(gate, disclose, candidate, id, read),
        },
    )?;
    Ok(Decision::Refused(shown.err().filter(|failure| {
        !failure.read_failed
            && failure.subject.is_none_or(|id| {
                failure.reason.is_some() && visible.iter().any(|row| row.entity == id)
            })
    })))
}

/// What `gate` answers over the `rows` of a `scope` it reads nothing beyond,
/// decided under `work`. A stop the gate met is the error, never its verdict.
pub fn gate_verdict(
    gate: &GateDecl,
    landing: &GateLanding,
    (scope, rows): (InvariantScope, &[ScopedRow]),
    work: &worth_exec::Work,
) -> Result<Result<(), GateRefusal>, Error> {
    super::gate_reads::decide_rows(work, |reads| gate.check(landing, scope, rows, reads))
}

fn paths(gate: &GateDecl) -> Paths<'_> {
    Paths {
        table: gate.table(),
        follows: gate.followed(),
        name: "branch gate",
    }
}

/// The rows of the `scope` `gate` chose, standing after the movement in id
/// order, each with how it stood before but not the rows it follows to,
/// every read of the draft tracked. The changed-rows scope also holds each
/// row the movement deleted, as it stood: a transition gate judges a
/// deletion like any other change. It holds, unchanged, each row reaching
/// one the movement changed.
pub fn gate_scope(
    gate: &GateDecl,
    scope: InvariantScope,
    (draft, moved): (&mut Draft, &Moved),
) -> Result<Vec<ScopedRow>, Error> {
    let changed = if scope == InvariantScope::Changed {
        moved.reaching(paths(gate), draft)?
    } else {
        BTreeSet::new()
    };
    let reading = ScopeReading {
        table: gate.table(),
        reads: gate.reads(),
        owner: gate.owner(),
        changed: Some(&changed),
        canonical_clusters: false,
    };
    let mut rows = load_scope(&reading, draft, scope)?;
    for row in &mut rows {
        row.before = Some(within(scope, moved.before(row.entity, gate.reads())?));
    }
    if scope == InvariantScope::Changed {
        let deleted = moved.deleted((gate.table(), gate.reads()), &rows)?;
        rows.extend(deleted);
        rows.sort_by_key(|row| row.entity);
    }
    Ok(rows)
}

/// How a row stood as `scope` reads it. A partition scope reads only its
/// partition, before as after: a row the movement brings in from another
/// partition did not stand in it, as a row it creates there did not, so a
/// partition gate — and the readiness a reader of that partition alone is
/// told of it — never learns what another partition held, nor that the row
/// stood there at all.
fn within(scope: InvariantScope, before: RowBefore) -> RowBefore {
    match (scope, before) {
        (InvariantScope::Partition(partition), RowBefore::Stood { scope, .. })
            if scope != partition =>
        {
            RowBefore::Absent
        }
        (_, before) => before,
    }
}

/// A failure is public only when both the use and its bound owner are public.
pub(crate) fn visible_pick(
    schema: &crate::Schema,
    candidate: &RowSpace,
    disclose: &GateDisclosure<'_>,
    id: EntityId,
    field: &crate::StandingField,
) -> Result<bool, Error> {
    if !disclose(id, candidate, crate::rows::PRESENCE)?
        || !disclose(id, candidate, field.source)?
        || !disclose(id, candidate, field.standing)?
    {
        return Ok(false);
    }
    for &link in schema.pick_links(field.source) {
        let Some(owner) = candidate.pick_owner(id, link)? else {
            return Ok(false);
        };
        if !disclose(owner, candidate, crate::rows::PRESENCE)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Decide the whole policy in declaration order before selecting a witness.
pub(crate) fn refused_gates(
    policy: &BranchPolicyDecl,
    landing: &GateLanding,
    (draft, moved): (&mut Draft, &Moved),
    mut indexes: super::RuleIndexes<'_>,
    disclosure: (Option<&GateDisclosure<'_>>, &RowSpace),
) -> Result<Vec<(GateId, Bypass, Option<GateRefusal>)>, Error> {
    let mut refused = Vec::new();
    for gate in policy.gates() {
        let (decision, bypass) = match gate {
            crate::PolicyGate::Rows(rule) => (
                gate_holds(rule, landing, (draft, moved), &mut indexes, disclosure)?,
                rule.bypass(),
            ),
            crate::PolicyGate::References(_, fields) => {
                let (disclose, candidate) = disclosure;
                let failures = indexes.candidate.broken(
                    indexes.schema,
                    fields,
                    None,
                    indexes
                        .fence
                        .as_mut()
                        .map(|(base, log)| (*base, &mut **log)),
                )?;
                if failures.is_empty() {
                    continue;
                }
                let mut visible = None;
                if let Some(disclose) = disclose {
                    for (id, field) in failures {
                        if visible_pick(indexes.schema, candidate, disclose, id, &field)? {
                            visible = Some(GateRefusal {
                                reason: Some("broken_reference"),
                                subject: Some(id),
                                read_failed: false,
                            });
                            break;
                        }
                    }
                }
                (Decision::Refused(visible), Bypass::Never)
            }
        };
        if let Decision::Refused(refusal) = decision {
            refused.push((gate.id(), bypass, refusal));
        }
    }
    Ok(refused)
}

/// Only the first disclosed, unwaived refusal can identify a gate.
pub(crate) fn enforce_gates(
    branch: worth_id::BranchId,
    refused: Vec<(GateId, Bypass, Option<GateRefusal>)>,
    mut waive: impl FnMut(GateId, Bypass) -> Result<bool, Error>,
) -> Result<Vec<GateId>, Error> {
    let mut bypassed = Vec::new();
    let mut hidden = false;
    for (gate, bypass, refusal) in refused {
        if waive(gate, bypass)? {
            bypassed.push(gate);
        } else if let Some(shown) = refusal {
            return Err(Error::GateRefused {
                gate,
                reason: shown.reason,
                subject: shown.subject,
            });
        } else {
            hidden = true;
        }
    }
    if hidden {
        Err(unreadable(branch))
    } else {
        Ok(bypassed)
    }
}

/// Re-evaluate a movement on its actual before and after heads. A ref
/// move without a commit has no recorded bypass. A sealed commit cannot
/// acquire a new bypass while waiting to publish.
pub fn require_gates(
    policy: &BranchPolicyDecl,
    (landing, bypassed): (&GateLanding, &[GateId]),
    (before, after): (&RowSpace, &RowSpace),
    (schema, candidate): (&crate::schema::Schema, &crate::indexes::IndexSet),
    disclose: Option<&GateDisclosure<'_>>,
    workers: worth_exec::ExecutionRequestPolicy,
) -> Result<(), Error> {
    let draft = &mut Draft::new(after.clone());
    let moved = if policy
        .gates()
        .iter()
        .any(|gate| matches!(gate, crate::PolicyGate::Rows(_)))
    {
        Moved::between(before, after)?
    } else {
        Moved::unchanged(before)
    };
    let work = super::standing_work(workers);
    let indexes = super::RuleIndexes {
        schema,
        candidate,
        work: &work,
        fence: None,
    };
    let refused = refused_gates(policy, landing, (draft, &moved), indexes, (disclose, after))?;
    enforce_gates(landing.target, refused, |id, _| Ok(bypassed.contains(&id))).map(drop)
}

impl crate::Snapshot {
    /// A reviewer can prove failure from one visible witness. Absence
    /// of a visible witness cannot certify a whole private destination.
    pub fn has_visible_break(
        &self,
        schema: &crate::Schema,
        fields: &[crate::StandingField],
        disclose: &GateDisclosure<'_>,
    ) -> Result<bool, Error> {
        for (id, field) in self.indexes.broken(schema, fields, None, None)? {
            if visible_pick(schema, &self.rows, disclose, id, &field)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
