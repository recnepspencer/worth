//! Power loss and cold opens. Each process opens on media that crashes at
//! a seeded operation (sometimes inside recovery itself). A cold open must
//! reproduce the acknowledged model exactly, or — for the step the crash
//! cut short — exactly one of the states that step could have published:
//! every branch ref, redo tip, sharing and protection row must match one
//! candidate, whose rows, derived values, indexes, audiences and effect
//! ledger are then checked in full.

use std::collections::BTreeSet;
use std::sync::Arc;

use dst_court::{Rng, Trace};
use worth_home::Home;
use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::{BranchRef, MAIN};
use worth_store::{FaultEffect, FaultPlan, MediaOp, RamDisk, RamMedia, SharedCachePool};
use worth_value::ManualClock;

use super::checks::{self, effect_state};
use super::model::{Effect, Model};
use super::{
    config, int, is_crash, must, schema, Crash, Sim, ACTION, ALARM, FIRED, UNSEEN, UNSEEN_BRANCH,
};

/// Opens a home on the disk, retrying through crashes inside recovery.
pub(super) fn open(
    disk: &RamDisk,
    clock: &Arc<ManualClock>,
    pool: &SharedCachePool,
    rng: &mut Rng,
    trace: &mut Trace,
    faults: bool,
) -> Home {
    loop {
        let plan = if faults && rng.chance(1, 2) {
            let effect = match rng.index(3) {
                0 => FaultEffect::CrashBefore,
                1 => FaultEffect::CrashAfter,
                _ => FaultEffect::TornWrite {
                    keep: rng.index(64),
                },
            };
            let reach = if rng.chance(1, 4) { 40 } else { 2_500 };
            FaultPlan::crash_at_step(1 + rng.below(reach), effect)
        } else {
            FaultPlan::none()
        };
        trace.note(format_args!("open with {plan:?}"));
        match Home::open(
            RamMedia::with_faults(disk, plan),
            schema((0, 1)),
            config(clock, pool),
        ) {
            Ok((home, _)) => {
                home.register_action(ACTION, |tx, occurrence| {
                    tx.put(
                        EntityId::new(ALARM, occurrence.schedule().slot(), 0),
                        FIRED,
                        int(occurrence.ordinal() as i64),
                    )
                })
                .expect("the action registers");
                return home;
            }
            Err(error) if is_crash(&error) => {
                trace.note("crashed during open");
                disk.crash();
            }
            Err(error) => panic!("a cold open refused: {error:?}"),
        }
    }
}

/// The process exits, the power fails, and a fault-free cold open must
/// hold exactly the acknowledged model.
pub(super) fn reopen_final(sim: &mut Sim, trace: &mut Trace) {
    sim.process = None;
    sim.disk.crash();
    // Reverse only the interval endpoints, keeping every slot kind and
    // every producer. Refusal must leave the acknowledged model recoverable.
    trace.note("refuse swapped interval endpoints");
    assert!(matches!(
        Home::open(
            RamMedia::new(&sim.disk),
            schema((1, 0)),
            config(&sim.clock, &sim.pool),
        ),
        Err(worth_relational::Error::Schema(_))
    ));
    // Lose two consecutive open replies, one after syncing the
    // incarnation and one after publishing its receipt. No edits to the
    // acknowledged model or caller-side gesture retirement are allowed.
    // A clean image defers its incarnation to the first write: that open
    // replies without touching the media, so there is no reply to lose.
    // Recovery replaces the manifest once. The receipt now lives in
    // durable_tail, written after the WAL sync and then synced separately.
    for plan in [
        FaultPlan::crash_at(MediaOp::Write, 1, FaultEffect::CrashBefore),
        FaultPlan::crash_at(MediaOp::Sync, 3, FaultEffect::CrashAfter),
    ] {
        trace.note(format_args!("interrupt incarnation coverage {plan:?}"));
        let (before, manifest) = (sim.disk.crashes(), sim.disk.contents("manifest"));
        let opened = Home::open(
            RamMedia::with_faults(&sim.disk, plan),
            schema((0, 1)),
            config(&sim.clock, &sim.pool),
        );
        if let Ok((_, report)) = opened {
            assert!(!report.writer_active, "an eager open outlived its crash");
            assert_eq!(sim.disk.crashes(), before);
            assert_eq!(sim.disk.contents("manifest"), manifest);
            trace.note("a clean open deferred its incarnation");
            break;
        }
        assert_eq!(sim.disk.crashes(), before + 1);
    }
    let home = open(&sim.disk, &sim.clock, &sim.pool, &mut sim.rng, trace, false);
    sim.process = Some(home);
    if settle(sim, &Crash::lost(), trace).is_err() {
        panic!("a fault-free media crashed");
    }
}

/// Power loss under (or between) steps, then cold opens on faulty media
/// until one recovers to the acknowledged model or one of `crash.afters`.
pub(super) fn recover(sim: &mut Sim, crash: Crash, trace: &mut Trace) {
    loop {
        sim.process = None;
        sim.disk.crash();
        let home = open(&sim.disk, &sim.clock, &sim.pool, &mut sim.rng, trace, true);
        sim.process = Some(home);
        match settle(sim, &crash, trace) {
            Ok(()) => return,
            Err(_) => trace.note("crashed again while checking the recovered home"),
        }
    }
}

/// Check the recovered refs as returned, before any caller can repair them.
fn settle(sim: &mut Sim, crash: &Crash, trace: &mut Trace) -> Result<(), Crash> {
    let refs = must(sim.home().branches(), "branches")?;
    assert!(refs.iter().all(|reference| reference.gesture().is_none()));
    let mut chosen = None;
    for candidate in std::iter::once(&sim.model).chain(&crash.afters) {
        if let Some(found) = matching(sim, candidate.clone(), &refs)? {
            chosen = Some(found);
            break;
        }
    }
    let Some(mut chosen) = chosen else {
        let mut found = Vec::new();
        for reference in &refs {
            let protection = must(sim.home().protection(reference.id()), "protection")?;
            found.push(format!(
                "{:?}: head {} redo {:?} {:?} row {protection:?}",
                reference.id(),
                reference.head(),
                reference.redo_tip().map(|tip| tip.to_string()),
                reference.sharing()
            ));
        }
        let wanted: Vec<String> = sim
            .model
            .branches
            .iter()
            .map(|(id, b)| {
                format!(
                    "{id:?}: head {} redo {:?} {:?} row {:?}",
                    b.head,
                    b.redo.map(|tip| tip.to_string()),
                    b.sharing,
                    b.protection
                )
            })
            .collect();
        panic!("the recovered refs match no candidate ({} after the step)\n recovered: {found:#?}\n acknowledged: {wanted:#?}", crash.afters.len());
    };
    if let (Some(regrant), Some(after)) = (crash.regrant, crash.afters.first()) {
        trace.note("re-issue the grant the crash left ambiguous");
        regrant.issue(sim, after)?;
        chosen.grants = after.grants.clone();
    }
    effects(sim, &mut chosen, crash)?;
    trace.note(format_args!(
        "recovered to {} branches",
        chosen.branches.len()
    ));
    sim.model = chosen;
    checks::all(sim)
}

/// `candidate` with the commit or branch the crashed step made renamed to
/// what the home holds, if every ref matches it.
fn matching(sim: &Sim, mut candidate: Model, refs: &[BranchRef]) -> Result<Option<Model>, Crash> {
    let unknown: Vec<BranchId> = refs
        .iter()
        .map(BranchRef::id)
        .filter(|id| !candidate.branches.contains_key(id))
        .collect();
    if let Some(reference) = candidate.branches.remove(&UNSEEN_BRANCH) {
        match unknown[..] {
            [id] => {
                candidate.branches.insert(id, reference);
                let grants = candidate
                    .grants
                    .branch
                    .remove(&UNSEEN_BRANCH)
                    .unwrap_or_default();
                candidate.grants.branch.insert(id, grants);
            }
            _ => return Ok(None),
        }
    }
    let ids: BTreeSet<BranchId> = refs.iter().map(BranchRef::id).collect();
    if ids != candidate.branches.keys().copied().collect() {
        return Ok(None);
    }
    for reference in refs {
        let head = reference.head();
        if candidate.branches[&reference.id()].head == UNSEEN
            && !candidate.commits.contains_key(&head)
        {
            rename(&mut candidate, head);
        }
        let model = &candidate.branches[&reference.id()];
        let protection = must(sim.home().protection(reference.id()), "protection")?;
        if model.head != head
            || model.redo != reference.redo_tip()
            || model.sharing != reference.sharing()
            || model.protection != protection
        {
            return Ok(None);
        }
    }
    Ok((!candidate.commits.contains_key(&UNSEEN)).then_some(candidate))
}

fn rename(candidate: &mut Model, id: CommitId) {
    let node = candidate.commits.remove(&UNSEEN).expect("an unseen commit");
    candidate.commits.insert(id, node);
    for branch in candidate.branches.values_mut() {
        if branch.head == UNSEEN {
            branch.head = id;
        }
    }
}

/// Adopts the recovered effect ledger: each effect at the candidate's
/// state (or, for a step that drove effects, at either end or claimed),
/// with the ids of effects an unseen commit enqueued filled in.
fn effects(sim: &Sim, chosen: &mut Model, crash: &Crash) -> Result<(), Crash> {
    let ledger: Vec<(u64, Effect)> = must(sim.home().effects(), "effects")?
        .iter()
        .map(|record| (record.id(), effect_state(record.state())))
        .collect();
    let mut placeholders: Vec<u64> = chosen
        .effects
        .keys()
        .copied()
        .filter(|id| *id > u64::MAX / 2)
        .collect();
    placeholders.sort_unstable_by(|a, b| b.cmp(a));
    let fresh: Vec<u64> = ledger
        .iter()
        .map(|(id, _)| *id)
        .filter(|id| !chosen.effects.contains_key(id))
        .collect();
    assert_eq!(
        fresh.len(),
        placeholders.len(),
        "effects the recovered ledger holds beyond the candidate: {fresh:?}"
    );
    for (placeholder, id) in placeholders.iter().zip(&fresh) {
        let state = chosen.effects.remove(placeholder).expect("a placeholder");
        chosen.effects.insert(*id, state);
        let origin = chosen.origins.remove(placeholder).expect("effect origin");
        chosen.origins.insert(*id, origin);
        for node in chosen.commits.values_mut() {
            node.effects
                .iter_mut()
                .filter(|effect| *effect == placeholder)
                .for_each(|effect| *effect = *id);
        }
    }
    assert_eq!(
        ledger.len(),
        chosen.effects.len(),
        "the recovered ledger's size"
    );
    for (id, state) in ledger {
        let (before, after) = (sim.model.effects.get(&id).copied(), chosen.effects[&id]);
        let claimed =
            state == Effect::InFlight && matches!(before, Some(Effect::Pending | Effect::InFlight));
        let reserved = state == Effect::Uncertain
            && matches!(before, Some(Effect::InFlight | Effect::Accepted));
        let reached = Some(state) == before
            || crash
                .afters
                .iter()
                .any(|model| model.effects.get(&id) == Some(&state));
        let admitted = state == after
            || (crash.loose && chosen.origins[&id] == MAIN && (reached || claimed || reserved));
        assert!(admitted, "effect {id} recovered {state:?}; acknowledged {before:?}, candidate {after:?}, loose={}", crash.loose);
        chosen.effects.insert(id, state);
    }
    Ok(())
}
