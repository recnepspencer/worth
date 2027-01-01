//! One gesture carrying rows onto a target, run as the merger and judged
//! by the two cross-branch laws against facts read independently of it.
//!
//! Source-Read Non-Exfiltration: every row and link edge the gesture
//! changed on the target is one the model lets the merger read on the
//! branch it came from, and lands exactly as the merger itself reads it
//! there (the source head for a merge, the picked commit for a pick, the
//! reverted commit's parent for a revert). A picked commit may be held by
//! several branches, each with its own veil; reading it on any one of
//! them is reading it.
//!
//! Target-Write Confinement: every row changed on the target, and both
//! endpoints of every link edge written there, is one the model lets the
//! merger write on the target. A refused gesture lands nothing: the target
//! keeps its head and every fact.

use dst_court::Trace;
use worth_query_host::{BranchId, CommitId, Error, Receipt, Session};
use worth_query_ops::OpsConflictReviewExt;

use super::super::governed_home::Gov;
use super::facts::Facts;
use super::ops::{branch, Gesture};
use super::world::World;

/// How many gestures of each kind landed rows, and how many were refused.
#[derive(Debug, Default)]
pub struct Tally {
    pub landed: [u64; 4],
    pub refused: [u64; 4],
    /// Gestures that landed a link edge.
    pub links: u64,
}

pub const KINDS: [&str; 4] = ["merge", "fast-forward", "pick", "revert"];

/// A gesture resolved against the world: its kind, target, the branches
/// its rows may be read from, and the merger's facts there.
struct Resolved {
    kind: usize,
    target: BranchId,
    sources: Vec<BranchId>,
    facts: Facts,
    run: Run,
}

enum Run {
    Merge(BranchId),
    Pick(CommitId),
    Revert(CommitId),
}

/// Runs `gesture` as the merger and judges it.
pub fn judge(
    world: &World,
    gesture: Gesture,
    tally: &mut Tally,
    trace: &mut Trace,
) -> Result<(), String> {
    let Some(resolved) = resolve(world, gesture).map_err(e)? else {
        trace.note("nothing to carry");
        return Ok(());
    };
    let truth = world.on(world.admin, resolved.target);
    let before = (
        truth.pin().map_err(e)?,
        Facts::read(world, &truth.pin().map_err(e)?).map_err(e)?,
    );
    let merger = world.on(world.merger, resolved.target);
    let outcome = run(&merger, &resolved.run);
    let pin = truth.pin().map_err(e)?;
    let after = Facts::read(world, &pin).map_err(e)?;
    let kind = KINDS[resolved.kind];
    match outcome {
        Err(error) => {
            trace.note(format!("{kind} refused: {}", error.spec().code));
            tally.refused[resolved.kind] += 1;
            if pin.commit() != before.0.commit() || after != before.1 {
                return Err(format!(
                    "a refused {kind} landed: {:?} -> {after:?}",
                    before.1
                ));
            }
            Ok(())
        }
        Ok(_) => {
            let changed = before.1.changed_rows(&after);
            let linked = before.1.changed_links(&after);
            trace.note(format!("{kind} landed rows {changed:?} links {linked:?}"));
            if !(changed.is_empty() && linked.is_empty()) {
                tally.landed[resolved.kind] += 1;
            }
            tally.links += u64::from(!linked.is_empty());
            for row in changed {
                confine(world, &resolved, row, kind)?;
                if after.rows.get(&row) != resolved.facts.rows.get(&row) {
                    return Err(format!(
                        "non-exfiltration: {kind} landed {row:?} as {:?}, the merger reads {:?} on the source",
                        after.rows.get(&row),
                        resolved.facts.rows.get(&row)
                    ));
                }
            }
            for (from, to) in linked {
                confine(world, &resolved, from, kind)?;
                confine(world, &resolved, to, kind)?;
                let landed = after.links.contains(&(from, to));
                if landed != resolved.facts.links.contains(&(from, to)) {
                    return Err(format!(
                        "non-exfiltration: {kind} left link {from:?}->{to:?} {landed}, unlike the merger's source facts"
                    ));
                }
            }
            Ok(())
        }
    }
}

/// Both laws for one row the gesture wrote on the target.
fn confine(
    world: &World,
    resolved: &Resolved,
    row: worth_query_decl::EntityId,
    kind: &str,
) -> Result<(), String> {
    if !(resolved.sources.iter()).any(|source| world.readable(row, *source)) {
        return Err(format!(
            "non-exfiltration: {kind} carried {row:?} ({:?}) the merger may not read on {:?}",
            world.scope_of(row),
            resolved.sources
        ));
    }
    if !world.writable(row, resolved.target) {
        return Err(format!(
            "target-write confinement: {kind} wrote {row:?} ({:?}) the merger may not write on {:?}",
            world.scope_of(row),
            resolved.target
        ));
    }
    Ok(())
}

fn run(merger: &Session<Gov>, run: &Run) -> Result<Receipt, Error> {
    let branches = merger.branches();
    match *run {
        Run::Merge(source) => branches.merge_branch(source, None, None),
        Run::Pick(commit) => branches.cherry_pick(commit),
        Run::Revert(commit) => branches.revert_commit(commit),
    }
}

/// The gesture's target, source and the merger's facts there; `None` when
/// there is nothing to carry.
fn resolve(world: &World, gesture: Gesture) -> Result<Option<Resolved>, Error> {
    let merger_facts = |branch: BranchId, at: Option<CommitId>| {
        let session = world.on(world.merger, branch);
        let pin = match at {
            Some(commit) => session.pin_at(worth_query_host::PinTarget::Commit(commit)),
            None => session.pin(),
        };
        // A source the merger may not even enter shows it nothing.
        pin.and_then(|pin| Facts::read(world, &pin))
            .unwrap_or_default()
    };
    let nth =
        |branch: BranchId, back: usize| -> Result<Option<(CommitId, Option<CommitId>)>, Error> {
            let log = world
                .on(world.admin, branch)
                .history()
                .commit_log(None, 4)?;
            let records = log.records();
            Ok(records
                .get(back % records.len().max(1))
                .map(|record| (record.commit(), record.parents().first().copied())))
        };
    Ok(match gesture {
        Gesture::Merge { target, source } => {
            let (target, source) = (branch(world, target), branch(world, source));
            if target == source {
                return Ok(None);
            }
            let preview = (world.on(world.admin, target).branches())
                .review(worth_query_host::ReviewTarget::Merge(source));
            let kind = usize::from(preview.is_ok_and(|review| review.fast_forward()));
            let facts = merger_facts(source, None);
            let sources = vec![source];
            Some(Resolved {
                kind,
                target,
                sources,
                facts,
                run: Run::Merge(source),
            })
        }
        Gesture::Pick {
            target,
            source,
            back,
        } => {
            let (target, source) = (branch(world, target), branch(world, source));
            let Some((commit, _)) = nth(source, back)? else {
                return Ok(None);
            };
            let sources = holders(world, commit);
            let readable = sources.iter().find(|branch| !world.branches[*branch].read);
            let facts = readable.map_or_else(Facts::default, |at| merger_facts(*at, Some(commit)));
            Some(Resolved {
                kind: 2,
                target,
                sources,
                facts,
                run: Run::Pick(commit),
            })
        }
        Gesture::Revert { target, back } => {
            let target = branch(world, target);
            let Some((commit, Some(parent))) = nth(target, back)? else {
                return Ok(None);
            };
            let facts = merger_facts(target, Some(parent));
            let sources = vec![target];
            Some(Resolved {
                kind: 3,
                target,
                sources,
                facts,
                run: Run::Revert(commit),
            })
        }
    })
}

/// Every live branch whose history holds `commit`.
fn holders(world: &World, commit: CommitId) -> Vec<BranchId> {
    (world.branches.keys().copied())
        .filter(|branch| {
            world
                .on(world.admin, *branch)
                .pin_at(worth_query_host::PinTarget::Commit(commit))
                .is_ok()
        })
        .collect()
}

fn e(error: Error) -> String {
    format!("{} ({error})", error.spec().code)
}
