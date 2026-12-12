//! What alice observes after a step, checked by two oracles as it is read.
//!
//! Fresh-View Equivalence: every surface alice keeps open (the docs page
//! under four paces and its sizes folded, judged by the certification
//! kit's `Lens`, and a memo) answers exactly what a fresh read of the head
//! answers, and a snapshot she pinned earlier answers every read exactly as
//! a snapshot of its commit pinned now. Observable posture moves bypass
//! pacing. A hidden relation edit can share a merge with a visible size
//! change, which keeps its ordinary pace. The required producer equals
//! its recomputation, and the posture watch reports every posture move
//! outside a clock step.
//!
//! Zero-Write Read-Only Law: all of it, with the commit log, a merge
//! preview, the devtools dock, the reconciliation status and the effect
//! posture, moves no durable byte and no head.

use std::collections::BTreeMap;

use worth_query_decl::{EntityRef, WorthRow};
use worth_query_host::{
    ChangeKind, Disclosed, DisclosedEntity, DisclosureFingerprint, EntityId, Error, Frame, Reading,
    Resolutions, RowChange,
};

use super::ops::Op;
use super::plan::Plan;
use super::program::{weight, Doc, Docs, Seen, Vault, Weight};
use super::world::World;

/// Alice's posture and everything she read under it, at the last step.
pub struct Last {
    posture: DisclosureFingerprint,
    visible: Vec<(usize, i64)>,
    page: Vec<(EntityId, i64, Disclosed<i64>)>,
}

impl Last {
    fn capture(
        posture: DisclosureFingerprint,
        docs: &[(bool, i64)],
        rows: &[DisclosedEntity<Doc>],
    ) -> Result<Self, String> {
        let visible = docs
            .iter()
            .enumerate()
            .filter_map(|(i, &(exists, size))| exists.then_some((i, size)))
            .collect();
        let mut page = Vec::new();
        for row in rows {
            let size = row
                .value(Doc::SIZE)
                .map_err(e)?
                .present()
                .ok_or("fresh view: withheld open size")?;
            page.push((row.entity(), size, row.value(Doc::COST).map_err(e)?));
        }
        Ok(Self {
            posture,
            visible,
            page,
        })
    }

    // A size edit can reorder the page. Compare disclosure per entity.
    fn disclosure(&self) -> BTreeMap<EntityId, Disclosed<i64>> {
        self.page.iter().map(|&(id, _, cost)| (id, cost)).collect()
    }

    /// The unpaced change stream resets on an observable relation move,
    /// even if a restamped filing leaves all the same docs visible. Only
    /// accept a mixed merge as paced when that stream reports size edits
    /// alone and fresh reads independently confirm unchanged access.
    fn keeps_pace(&self, now: &Self, op: &Op, changes: &Frame<u64, Vec<RowChange>>) -> bool {
        if !op.writes_vault_only() || matches!(changes, Frame::Reset(_)) {
            return false;
        }
        if self.page == now.page && self.visible == now.visible {
            return true;
        }
        let (Op::Merge, Frame::Delta(rows)) = (op, changes) else {
            return false;
        };
        let size = ChangeKind::Updated {
            aspect_mask: 1 << (1 + Doc::SIZE.index()),
        };
        let visible = |&(i, _): &(usize, i64)| i;
        self.visible
            .iter()
            .map(visible)
            .eq(now.visible.iter().map(visible))
            && self.disclosure() == now.disclosure()
            && !rows.is_empty()
            && rows
                .iter()
                .all(|row| row.row == Doc::NAME && row.kind == size)
    }
}

/// What alice observes: equal across twins, whatever the hidden writes.
#[derive(Debug, Eq, PartialEq)]
pub struct Observed {
    /// Each row's size, which doc it is, and its cost as disclosed.
    pub page: Vec<(Option<i64>, Option<usize>, Option<i64>)>,
    pub total: (u64, i64),
    /// Per known doc: whether it exists for her, and its memoized size.
    pub docs: Vec<(bool, i64)>,
    /// Whether the immediate live page delivered this step.
    pub immediate: bool,
    /// Whether the debounced page delivered this step.
    pub debounce: bool,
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

/// Observes `world` after a step, checking both oracles.
pub fn observe(
    world: &mut World,
    (plan, twin): (&Plan, usize),
    (op, last): (&Op, &mut Option<Last>),
) -> Result<Observed, String> {
    let (writes, head) = (world.writes(), world.editor.pin().map_err(e)?.commit());
    let observed = read(world, (plan, twin), op, last)?;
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
    op: &Op,
    last: &mut Option<Last>,
) -> Result<Observed, String> {
    let pin = world.alice.pin().map_err(e)?;
    let posture = pin.disclosure_fingerprint().map_err(e)?;
    let docs = (plan.docs.iter())
        .map(|doc| memo(&pin, doc[twin]))
        .collect::<Result<Vec<_>, String>>()?;
    let now = Last::capture(posture, &docs, pin.query(Docs).map_err(e)?.rows())?;
    let posture_moved = last.as_ref().is_some_and(|last| last.posture != posture);
    let clock_step = op.moves_clock();
    let (changes, missed) = world
        .surfaces
        .postures
        .poll()
        .map_err(|error| error.to_string())?;
    if posture_moved && !clock_step && changes.is_empty() && missed == 0 {
        return Err("fresh view: alice's posture moved and the posture watch was not told".into());
    }
    let delta = world.surfaces.changes.poll().map_err(e)?;
    let hidden_relation_move = last
        .as_ref()
        .is_some_and(|last| last.keeps_pace(&now, op, &delta));
    *last = Some(now);
    let seen = (world.surfaces.docs).judge(&world.alice, posture_moved && !hidden_relation_move)?;
    let cold = seen.fold.ok_or("fresh view: the docs lens folds sizes")?;
    let fresh_page = (world.alice.pin().map_err(e)?).query(Docs).map_err(e)?;
    held(world, (plan, twin))?;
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
        immediate: seen.immediate(),
        debounce: matches!(seen.frames[1], "reset" | "delta"),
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
    let row = snapshot.row(doc).map_err(e)?;
    let cost = (row.cost.present())
        .ok_or_else(|| format!("{doc:?} withholds its cost from the editor"))?;
    let produced = snapshot.produced::<Weight, Doc>(doc).map_err(e)?;
    match produced == Some(weight(row.size, cost)) {
        true => Ok(()),
        false => Err(format!(
            "fresh view: {doc:?} weighs {produced:?} for a row {}/{}",
            row.size, cost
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
