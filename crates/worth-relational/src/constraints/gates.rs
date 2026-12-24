//! Branch quality gates, decided by the spine on every movement of a
//! governed branch's ref. A gate reads its one scope through the draft it
//! is given — a sealing commit's tracked draft, so the writer fence
//! re-proves every row it relied on, or a draft over the head a ref move
//! lands on, read under the writer lock — and how each row it reads
//! stood on the head before the movement ([`Moved`]), so a gate may judge
//! a transition, or read only the rows the movement changed. Along each
//! path it follows a gate also reads public projections of other owners'
//! rows, and a movement that changes one of those, or an edge to it,
//! changes the rows that reach it too. A refused gate may identify a
//! witness only after deciding again under disclosure.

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
                |reads| gate.check(landing, scope, rows, Some(reads)),
            )
        } else {
            Ok(gate.check(landing, scope, rows, None))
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

/// Every gate of `policy` that refuses `landing` over `draft`, in
/// declaration order, with how each may be bypassed. What the movement
/// changed is worked out by `moved`, only when the policy has a gate.
pub(crate) fn refused_gates(
    policy: &BranchPolicyDecl,
    landing: &GateLanding,
    draft: &mut Draft,
    moved: impl FnOnce(&Draft) -> Result<Moved, Error>,
    mut indexes: super::RuleIndexes<'_>,
    disclosure: (Option<&GateDisclosure<'_>>, &RowSpace),
) -> Result<Vec<(GateId, Bypass, Option<GateRefusal>)>, Error> {
    if policy.gates().is_empty() {
        return Ok(Vec::new());
    }
    let moved = moved(draft)?;
    let mut refused = Vec::new();
    for gate in policy.gates() {
        if let Decision::Refused(refusal) =
            gate_holds(gate, landing, (draft, &moved), &mut indexes, disclosure)?
        {
            refused.push((gate.id(), gate.bypass(), refusal));
        }
    }
    Ok(refused)
}

/// Names the first disclosed refusal, or returns the uniform denial: for a ref move that makes no commit,
/// which has nowhere to record a bypass, so none is admitted. The move
/// lands `after` over `before`.
pub fn require_gates(
    policy: &BranchPolicyDecl,
    landing: &GateLanding,
    (before, after): (&RowSpace, &RowSpace),
    schema: &crate::schema::Schema,
    candidate: &crate::indexes::IndexSet,
    disclose: Option<&GateDisclosure<'_>>,
) -> Result<(), Error> {
    let draft = &mut Draft::new(after.clone());
    let moved = |_: &Draft| Moved::between(before, after);
    let work = worth_exec::issue_root_work(
        worth_exec::ExecutionRequestPolicy::Serial,
        worth_exec::unbounded_budget(),
        worth_exec::uncancellable_token(),
    );
    let indexes = super::RuleIndexes {
        schema,
        candidate,
        work: &work,
        fence: None,
    };
    let refused = refused_gates(policy, landing, draft, moved, indexes, (disclose, after))?;
    for (gate, _, refusal) in &refused {
        if let Some(shown) = refusal {
            return Err(Error::GateRefused {
                gate: *gate,
                reason: shown.reason,
                subject: shown.subject,
            });
        }
    }
    if refused.is_empty() {
        Ok(())
    } else {
        Err(unreadable(landing.target))
    }
}
