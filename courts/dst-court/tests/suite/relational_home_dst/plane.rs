//! The home-wide planes no branch movement may rewind: the guest's grants
//! and revocations, disclosed reads (never stale, never over-privileged,
//! under a fingerprint that holds while the audience's rights do) and
//! keyed runs (executed once, then replayed or refused).

use dst_court::Trace;
use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_home::{KeyedOutcome, KeyedRun, Landed, Receipt};
use worth_id::{BranchId, EntityId};
use worth_relational::{Error, ReadView, MAIN};
use worth_value::{Clock, Value};

use super::checks::rights;
use super::edits::{apply, apply_model, cell_fields, of_table, Act};
use super::model::{entities, Model, READ, SENSITIVE};
use super::{
    attempt_after, commit_of, int, landed, must, Crash, Sim, ADMIN, CELL, GRANT, GUEST, NOTE,
    PUBLIC, UNSEEN, VALUE,
};

fn rights_of(bits: u8) -> Rights {
    if bits & SENSITIVE != 0 {
        Rights::of(&[Ability::Read, Ability::ReadSensitive])
    } else {
        Rights::of(&[Ability::Read])
    }
}

pub(super) fn admin_grant(branch: BranchId) -> Grant {
    Grant::allow(
        EntityId::new(GRANT, 1 << 32 | branch.get(), 0),
        ADMIN,
        Rights::of(&[Ability::Enter, Ability::Commit]),
        GrantTarget::Branch(branch),
    )
}

/// Try the sampled issuer first. Only MAIN may change the guest's grants.
pub(super) fn grant(sim: &mut Sim, step: usize, trace: &mut Trace) -> Result<BranchId, Crash> {
    let on = sim.branch();
    let target = sim.branch();
    let bits = if sim.rng.chance(1, 2) {
        READ | SENSITIVE
    } else {
        READ
    };
    let mut after = sim.model.clone();
    let held: Vec<EntityId> = after
        .grants
        .branch
        .get(&target)
        .map(|grants| grants.keys().copied().collect())
        .unwrap_or_default();
    let change = match sim.rng.index(3) {
        0 => match after.grants.scope.take() {
            Some((id, _)) => (GrantTarget::Scope(PUBLIC), id, None),
            None => {
                let id = sim.entity(GRANT);
                after.grants.scope = Some((id, bits));
                (GrantTarget::Scope(PUBLIC), id, Some(bits))
            }
        },
        1 if !held.is_empty() => {
            let id = *sim.rng.pick(&held).expect("a pick from a non-empty pool");
            after
                .grants
                .branch
                .get_mut(&target)
                .expect("held")
                .remove(&id);
            (GrantTarget::Branch(target), id, None)
        }
        _ => {
            let id = sim.entity(GRANT);
            after
                .grants
                .branch
                .entry(target)
                .or_default()
                .insert(id, bits);
            (GrantTarget::Branch(target), id, Some(bits))
        }
    };
    let (grant_target, id, granted) = change;
    trace.op(
        step,
        format_args!(
            "on {on:?}: {} {id:?} on {grant_target} bits={granted:?}",
            if granted.is_some() { "grant" } else { "revoke" }
        ),
    );
    let rows = (**after.rows(MAIN)).clone();
    let regrant = Regrant {
        target: grant_target,
        id,
        bits: granted,
    };
    if on != MAIN {
        let grants = || {
            let mut tx = must(sim.home().begin(MAIN, None), "begin grant inspection")?;
            must(tx.list_grants(grant_target), "read grants")
        };
        let before = grants()?;
        let outcome = regrant.submit(sim, on)?;
        assert!(matches!(
            landed(outcome, &sim.model)?,
            Err(Error::EffectPosture { branch }) if branch == on
        ));
        assert_eq!(grants()?, before, "refused preview changed shared grants");
        trace.note("  preview refused, issue from MAIN");
    }
    let receipt = regrant.issue(sim, &after).map_err(|crash| Crash {
        regrant: Some(regrant),
        ..crash
    })?;
    after.land(MAIN, commit_of(&receipt), rows, Vec::new(), None);
    sim.model = after;
    Ok(target)
}

/// A grant (`bits`) or revoke of `id`: one idempotent home write.
#[derive(Clone, Copy)]
pub(super) struct Regrant {
    target: GrantTarget,
    id: EntityId,
    bits: Option<u8>,
}

impl Regrant {
    /// Commits the write; a crash leaves it ambiguous.
    pub(super) fn issue(&self, sim: &Sim, after: &Model) -> Result<Receipt, Crash> {
        Ok(landed(self.submit(sim, MAIN)?, after)?
            .unwrap_or_else(|error| panic!("grant commit refused: {error:?}")))
    }

    fn submit(&self, sim: &Sim, on: BranchId) -> Result<worth_home::CommitOutcome, Crash> {
        let mut tx = must(sim.home().begin(on, None), "begin")?;
        match self.bits {
            Some(bits) => must(
                tx.grant(&Grant::allow(self.id, GUEST, rights_of(bits), self.target)),
                "grant",
            )?,
            None => must(tx.revoke(self.target, self.id), "revoke")?,
        }
        Ok(sim.home().commit(tx))
    }
}

/// Recipe 1 sums visible values; recipe 2 sums disclosed sensitive notes.
fn produce(view: &ReadView, recipe: u64) -> Result<Vec<Value>, worth_relational::Error> {
    let mut total = 0;
    for entity in view.ordered(VALUE, 0, Value::Int(i64::MIN)..=Value::Int(i64::MAX))? {
        let aspect = if recipe == 1 { VALUE } else { NOTE };
        let row = view.get(entity, aspect)?;
        if let Some(Value::Int(value)) = row.as_ref().and_then(|row| row.fields()[0].value()) {
            total += value + 1_000;
        }
    }
    Ok(vec![Value::Int(total)])
}

/// A recipe read through a view must equal what it computes from the model
/// for that audience now, and a fresh view of the same audience must
/// disclose under the same fingerprint, so an output keyed by it is reused
/// only while what its audience may see stands.
pub(super) fn disclosed(sim: &mut Sim, step: usize, trace: &mut Trace) -> Result<BranchId, Crash> {
    let branch = sim.branch();
    let principal = if sim.rng.chance(1, 2) { ADMIN } else { GUEST };
    let recipe = sim.rng.range(1, 2);
    let rows = sim.model.rows(branch).clone();
    let mut expected = 0;
    for (entity, scope) in entities(&rows).filter(|(entity, _)| entity.table() == CELL) {
        let bits = rights(sim, principal, scope);
        let aspect = if recipe == 1 { VALUE } else { NOTE };
        let disclosed = bits & READ != 0
            && (recipe == 1 || bits & SENSITIVE != 0)
            && rows.contains_key(&(entity, VALUE.get()));
        if let Some(Value::Int(value)) = rows
            .get(&(entity, aspect.get()))
            .and_then(|fields| fields.first())
            .filter(|_| disclosed)
        {
            expected += value + 1_000;
        }
    }
    trace.op(
        step,
        format_args!("disclosed recipe {recipe} on {branch:?} as {principal:?}: expect {expected}"),
    );
    let view = must(sim.home().view(branch, principal, None), "view")?;
    let value = must(produce(&view, recipe), "disclosed")?;
    assert_eq!(
        value,
        int(expected),
        "disclosed recipe {recipe} is stale or over-privileged"
    );
    let again = must(sim.home().view(branch, principal, None), "view")?;
    assert_eq!(
        must(view.posture(), "posture")?,
        must(again.posture(), "posture")?,
        "an unchanged audience discloses under one posture"
    );
    Ok(branch)
}

/// A keyed run executes once per key, then replays for the same request
/// and conflicts for another — undo or reopen notwithstanding.
pub(super) fn keyed(sim: &mut Sim, step: usize, trace: &mut Trace) -> Result<BranchId, Crash> {
    let branch = sim.branch();
    let (key, request) = ([sim.rng.below(4) as u8; 32], [sim.rng.below(2) as u8; 32]);
    let issued = sim.clock.wall().expect("the manual clock reads");
    let mut rows = (**sim.model.rows(branch)).clone();
    let cells = of_table(&rows, CELL);
    let act = match cells.is_empty() {
        true => None,
        false => Some(Act::Put {
            entity: *sim.rng.pick(&cells).expect("a pick from a non-empty pool"),
            aspect: VALUE,
            fields: cell_fields(sim, VALUE),
        }),
    };
    let known = sim.model.receipts.get(&(branch, key)).copied();
    trace.op(
        step,
        format_args!(
            "run_with_key {branch:?} key={} request={} known={:?} act={act:?}",
            key[0],
            request[0],
            known.map(|(r, _)| r[0])
        ),
    );
    if let Some(act) = &act {
        apply_model(&mut rows, act);
    }
    let mut after = sim.model.clone();
    after.receipts.insert((branch, key), (request, issued));
    after.advance(branch, UNSEEN, rows.clone(), Vec::new(), None, None);
    if branch != MAIN && !sim.model.receipts.keys().any(|(id, _)| *id == branch) {
        must(
            sim.home().act(MAIN, |tx| tx.grant(&admin_grant(branch))),
            "branch admin",
        )?;
    }
    let run = KeyedRun::new(branch, ADMIN.into(), key, request, issued);
    let mut ran = 0;
    let outcome = attempt_after(
        sim.home().run_with_key(run, None, |tx, _| {
            ran += 1;
            act.as_ref().map_or(Ok(()), |act| apply(tx, act))
        }),
        &after,
    )?;
    match (
        outcome.unwrap_or_else(|error| panic!("run_with_key refused: {error:?}")),
        known,
    ) {
        (KeyedOutcome::Executed((), Landed::Published(receipt)), None) => {
            sim.model.receipts.insert((branch, key), (request, issued));
            sim.model
                .land(branch, commit_of(&receipt), rows, Vec::new(), None);
        }
        (KeyedOutcome::Replayed { issued: first, .. }, Some((same, at))) if same == request => {
            assert_eq!(first, at, "a replay answers the first issue")
        }
        (KeyedOutcome::Conflict, Some((other, _))) if other != request => {}
        (KeyedOutcome::Indeterminate(_), _) => return Err(Crash::after(&after)),
        (outcome, known) => panic!(
            "run_with_key (known receipt {:?}) answered {}",
            known.map(|(r, _)| r[0]),
            keyed_name(&outcome)
        ),
    }
    assert!(
        ran <= usize::from(known.is_none()),
        "a replayed or conflicting run executed its action"
    );
    Ok(branch)
}

fn keyed_name<R>(outcome: &KeyedOutcome<R>) -> &'static str {
    match outcome {
        KeyedOutcome::Executed(..) => "Executed",
        KeyedOutcome::Replayed { .. } => "Replayed",
        KeyedOutcome::InFlight => "InFlight",
        KeyedOutcome::Conflict => "Conflict",
        KeyedOutcome::Indeterminate(_) => "Indeterminate",
        KeyedOutcome::IdempotencyUnknown => "IdempotencyUnknown",
    }
}
