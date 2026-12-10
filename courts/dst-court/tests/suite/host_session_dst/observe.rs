//! What alice observes after a step, checked by two oracles as it is read.
//!
//! Fresh-View Equivalence: every surface alice keeps open (four live pages,
//! a live fold, a memo) answers exactly what a fresh read of the head
//! answers, and a snapshot she pinned earlier answers every read exactly as
//! a snapshot of its commit pinned now; a posture move is evaluated at once, never
//! held back by a live page's pace; the required producer equals its recomputation; and a
//! moved posture outside a clock step is told to the posture watch.
//!
//! Zero-Write Read-Only Law: all of it, with the commit log, a merge
//! preview, the devtools dock, the reconciliation status and the effect
//! posture, moves no durable byte and no head.

use worth_query_decl::EntityRef;
use worth_query_host::{
    Aggregate, Disclosed, DisclosedEntity, DisclosureFingerprint, Error, Folded, Frame, Live, Pace,
    Reading, Resolutions,
};

use super::plan::Plan;
use super::program::{weight, Doc, Docs, Seen, Vault, Weight};
use super::world::{World, POLICIES};

/// What alice observes: equal across twins, whatever the hidden writes.
#[derive(Debug, Eq, PartialEq)]
pub struct Observed {
    /// Each row's size, which doc it is, and its cost as disclosed.
    pub page: Vec<(Option<i64>, Option<usize>, Option<i64>)>,
    pub total: (u64, i64),
    /// Per known doc: whether it exists for her, and its memoized size.
    pub docs: Vec<(bool, i64)>,
    /// Whether the immediate watch delivered this step.
    pub immediate: bool,
    pub posture_moved: bool,
}

pub fn digest(rows: &[DisclosedEntity<Doc>]) -> String {
    let rows: Vec<String> = (rows.iter())
        .map(|row| {
            let code = |error: Error| error.spec().code;
            let size = row.value(Doc::SIZE).map(Disclosed::present).map_err(code);
            let cost = row.value(Doc::COST).map(Disclosed::present).map_err(code);
            format!("{:?}{size:?}{cost:?}", row.entity())
        })
        .collect();
    rows.join(";")
}

/// The fold as of a poll now.
fn folded(live: &mut Live<Vault, Docs, Folded>) -> Result<Aggregate, String> {
    live.poll().map_err(e)?;
    live.folded()
        .ok_or_else(|| "a polled fold holds a value".to_owned())
}

/// Observes `world` after a step, checking both oracles.
pub fn observe(
    world: &mut World,
    (plan, twin): (&Plan, usize),
    (clock_step, last): (bool, &mut Option<DisclosureFingerprint>),
) -> Result<Observed, String> {
    let (writes, head) = (world.writes(), world.editor.pin().map_err(e)?.commit());
    let observed = read(world, (plan, twin), clock_step, last)?;
    read_only_surfaces(world, plan.feature(twin))?;
    let after = (world.writes(), world.editor.pin().map_err(e)?.commit());
    if after != (writes, head) {
        return Err(format!(
            "zero-write: reading moved the home: {:?} -> {:?}",
            (writes, head),
            after
        ));
    }
    Ok(observed)
}

fn e(error: Error) -> String {
    format!("{} ({error})", error.spec().code)
}

fn read(
    world: &mut World,
    (plan, twin): (&Plan, usize),
    clock_step: bool,
    last: &mut Option<DisclosureFingerprint>,
) -> Result<Observed, String> {
    let pin = world.alice.pin().map_err(e)?;
    let posture = pin.disclosure_fingerprint().map_err(e)?;
    let posture_moved = last.is_some_and(|last| last != posture);
    *last = Some(posture);
    let (changes, missed) = world
        .surfaces
        .postures
        .poll()
        .map_err(|error| error.to_string())?;
    if posture_moved && !clock_step && changes.is_empty() && missed == 0 {
        return Err("fresh view: alice's posture moved and the posture watch was not told".into());
    }
    let fresh_page = (world.alice.pin().map_err(e)?).query(Docs).map_err(e)?;
    let fresh = digest(fresh_page.rows());
    let mut immediate = false;
    for (index, (watch, rows, delivered)) in world.surfaces.watches.iter_mut().enumerate() {
        let policy = POLICIES[index];
        let framed = match watch.poll().map_err(e)? {
            Frame::Reset(page) => {
                *rows = page.into_rows();
                true
            }
            Frame::Delta(deltas) => {
                deltas.into_iter().for_each(|delta| delta.apply(rows));
                true
            }
            Frame::Pending { .. } | Frame::Quiet => false,
        };
        if framed {
            let page = digest(rows);
            if page != fresh {
                return Err(format!(
                    "fresh view: the {policy} watch delivered {page}, head is {fresh}"
                ));
            }
            immediate |= index == 0;
            *delivered = Some(page);
        } else {
            // A live page that delivered nothing new is current when it is
            // immediate, or when the posture moved: a posture move is
            // evaluated at once, whatever the pace still holds.
            let current = delivered.as_deref() == Some(fresh.as_str());
            if (index == 0 || posture_moved) && !current {
                return Err(format!(
                    "fresh view: the {policy} watch serves a stale page"
                ));
            }
        }
    }
    let live = folded(&mut world.surfaces.total)?;
    let mut fresh_fold = (world.alice.live(Docs, Pace::immediate()).map_err(e)?).fold(Doc::SIZE);
    let cold = folded(&mut fresh_fold)?;
    if (live.count, live.sum) != (cold.count, cold.sum) {
        return Err(format!(
            "fresh view: the live aggregate is {live:?}, a fresh one {cold:?}"
        ));
    }
    held(world, (plan, twin))?;
    let docs = (plan.docs.iter())
        .map(|doc| memo(&pin, doc[twin]))
        .collect::<Result<Vec<_>, String>>()?;
    for doc in &plan.docs {
        settled(world, doc[twin])?;
    }
    // Rows of equal size are ordered by the ids each twin minted, so the
    // twins compare the page as the rows it lists, by size.
    let mut page: Vec<(Option<i64>, Option<usize>, Option<i64>)> = (fresh_page.rows().iter())
        .map(|row| {
            let index = row.id().ok().and_then(|doc| plan.index(doc, twin));
            let cost = row.value(Doc::COST).ok().and_then(Disclosed::present);
            (
                row.value(Doc::SIZE).ok().and_then(Disclosed::present),
                index,
                cost,
            )
        })
        .collect();
    if !page.windows(2).all(|pair| pair[0].0 <= pair[1].0) {
        return Err(format!(
            "fresh view: the page is not ordered by size: {page:?}"
        ));
    }
    page.sort();
    Ok(Observed {
        page,
        total: (cold.count, cold.sum),
        docs,
        immediate,
        posture_moved,
    })
}

/// Whether `doc` exists for the pin's reader, and its memoized size,
/// which must equal a direct read.
fn memo(
    pin: &worth_query_host::PinnedSnapshot<Vault>,
    doc: EntityRef<Doc>,
) -> Result<(bool, i64), String> {
    let rows = [doc.id()];
    let memoized = pin
        .produce::<Seen>(Reading::of(b"seen").rows(&rows), |reads| {
            Ok(match reads.exists(doc)? {
                true => reads.row(doc)?.size,
                false => -1,
            })
        })
        .map_err(e)?;
    let exists = pin.exists(doc).map_err(e)?;
    let direct = match exists {
        true => pin.row(doc).map_err(e)?.size,
        false => -1,
    };
    if memoized != direct {
        return Err(format!(
            "fresh view: the memo answered {memoized} for {doc:?}, a read {direct}"
        ));
    }
    Ok((exists, direct))
}

/// The snapshot alice holds answers every read exactly as one of its
/// commit pinned now: under her authority as it stands, never as it stood
/// when she pinned it. It is pinned afresh every few steps, so it reads
/// docs, and a refusal on both sides (its commit rewound away) re-pins it.
fn held(world: &mut World, (plan, twin): (&Plan, usize)) -> Result<(), String> {
    if !plan.docs.is_empty() && plan.ops % 5 == 0 {
        world.surfaces.held = world.alice.pin().map_err(e)?;
    }
    let held = &world.surfaces.held;
    let fresh = (world.alice.pin_at(held.commit()).map_err(e))
        .and_then(|fresh| answers(&fresh, plan, twin));
    match (answers(held, plan, twin), fresh) {
        (Ok(kept), Ok(fresh)) if kept == fresh => Ok(()),
        (Err(_), Err(_)) => {
            world.surfaces.held = world.alice.pin().map_err(e)?;
            Ok(())
        }
        (kept, fresh) => Err(format!(
            "fresh view: the held snapshot answered {kept:?}, a fresh pin of its commit {fresh:?}"
        )),
    }
}

/// What `pin` answers alice: the docs page, and per known doc whether it
/// exists, its size and its memoized size, each read's refusal by code.
fn answers(
    pin: &worth_query_host::PinnedSnapshot<Vault>,
    plan: &Plan,
    twin: usize,
) -> Result<Vec<String>, String> {
    let page = pin.query(Docs).map_err(e)?;
    let mut answers = vec![digest(page.rows())];
    for doc in plan.docs.iter().map(|doc| doc[twin]) {
        let code = |error: Error| error.spec().code;
        let exists = pin.exists(doc).map_err(code);
        let size = pin.row(doc).map(|row| Some(row.size)).map_err(code);
        let rows = [doc.id()];
        let memoized = pin
            .produce::<Seen>(Reading::of(b"seen").rows(&rows), |reads| {
                Ok(match reads.exists(doc)? {
                    true => reads.row(doc)?.size,
                    false => -1,
                })
            })
            .map_err(code);
        answers.push(format!("{doc:?}: {exists:?} {size:?} {memoized:?}"));
    }
    Ok(answers)
}

/// The required producer's output for `doc` equals its recomputation.
fn settled(world: &World, doc: EntityRef<Doc>) -> Result<(), String> {
    let snapshot = world.editor.pin().map_err(e)?;
    if !snapshot.exists(doc).map_err(e)? {
        return Ok(());
    }
    let row = snapshot.get(doc).map_err(e)?;
    let produced = snapshot.produced::<Weight, Doc>(doc).map_err(e)?;
    match produced == Some(weight(row.size, row.cost)) {
        true => Ok(()),
        false => Err(format!(
            "fresh view: {doc:?} weighs {produced:?} for a row {}/{}",
            row.size, row.cost
        )),
    }
}

/// The read-only surfaces the zero-write law covers beyond alice's reads.
fn read_only_surfaces(
    world: &mut World,
    feature: Option<worth_query_host::BranchId>,
) -> Result<(), String> {
    world.alice.commit_log(None, 8).map_err(e)?;
    world.editor.commit_log(None, 8).map_err(e)?;
    world
        .surfaces
        .dock
        .refresh(&world.alice)
        .map_err(|error| error.to_string())?;
    world.home.reconciliation_status().map_err(e)?;
    world.home.effects().effect_posture().map_err(e)?;
    world
        .home
        .governance()
        .protection(worth_query_host::MAIN)
        .map_err(e)?;
    if let Some(feature) = feature {
        // A merge preview may be refused (the feature deleted, or
        // nothing to merge); it must still write nothing.
        let _previewed = (world.editor.branches())
            .preview_merge(feature, &Resolutions::new())
            .is_ok();
    }
    Ok(())
}
