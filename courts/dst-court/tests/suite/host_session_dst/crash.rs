//! Crash/Reopen & Watermark Consistency: a crash between steps loses
//! nothing acknowledged. Every principal's posture is byte-identical after
//! reopening (no host shadow state rebuilt it), the rows each audience
//! sees, the branch protection and every effect's state are unchanged,
//! and keyed runs keep answering by the retention watermark. An injected
//! sync fault makes one write indeterminate: after reopening, its commit
//! landed whole or not at all, and an acknowledged one always landed.

use worth_query_decl::EntityId;
use worth_query_host::{Acted, Run, SnapshotRead, MAIN};
use worth_query_ops::DisclosureFingerprint;
use worth_query_ops::PinnedSnapshotOpsExt;
use worth_store::{FaultEffect, FaultPlan, MediaOp};

use super::ops::Answer;
use super::plan::Plan;
use super::program::{Doc, Docs, Edit, FiledIn};
use super::world::World;

/// What must survive a crash unchanged.
#[derive(Debug, Eq, PartialEq)]
struct Durable {
    postures: Vec<DisclosureFingerprint>,
    pages: Vec<String>,
    protection: String,
    effects: Vec<String>,
}

fn durable(world: &World, (plan, twin): (&Plan, usize)) -> Durable {
    let ids = world.ids;
    let audiences: [EntityId; 3] = [ids.alice, ids.editor, ids.bob];
    let session = |who| world.home.session(who).expect("a session opens");
    let postures = (audiences.iter())
        .map(|who| {
            session(*who)
                .pin()
                .expect("pins")
                .disclosure_fingerprint()
                .expect("a posture")
        })
        .collect();
    let pages = (audiences.iter())
        .map(|who| {
            let page = (session(*who).pin().expect("pins"))
                .query(Docs)
                .expect("a page");
            super::observe::digest(page.rows())
        })
        .collect();
    let ledger = &world.home;
    let effects = (plan.effects.iter())
        .map(|ids| {
            format!(
                "{:?}",
                worth_query_ops::OpsHome::new(ledger)
                    .effect(ids[twin])
                    .map(|e| e.state())
            )
        })
        .collect();
    let protection = format!(
        "{:?}",
        worth_query_ops::OpsHome::new(&world.home)
            .governance()
            .protection(MAIN)
    );
    Durable {
        postures,
        pages,
        protection,
        effects,
    }
}

/// Crashes `world` between steps and reopens it, with `faults` planned.
fn reopen(world: World, (plan, twin): (&Plan, usize), faults: Option<FaultPlan>) -> World {
    let World {
        disk,
        clock,
        ids,
        memo,
        ..
    } = world;
    disk.crash();
    let mut world = World::reopen(disk, clock, ids, faults, memo);
    if let Some(feature) = plan.feature(twin) {
        let session = world.home.session(ids.editor).expect("a session opens");
        if session.branches().switch(feature).is_ok() {
            world.feature = Some(session);
        }
    }
    world
}

/// A crash between steps: everything acknowledged is as it was.
pub fn crash(world: World, (plan, twin): (&Plan, usize)) -> (World, Answer) {
    let before = durable(&world, (plan, twin));
    let world = reopen(world, (plan, twin), None);
    let after = durable(&world, (plan, twin));
    assert_eq!(after, before, "crash/reopen changed what was acknowledged");
    (world, Answer::Done)
}

/// One editor insert under an injected sync fault, then a crash: the
/// insert landed whole or not at all, and if it was acknowledged, landed.
pub fn fault(
    world: World,
    (plan, twin): (&Plan, usize),
    (after, size): (bool, i64),
) -> (World, Answer) {
    let (world, _) = crash(world, (plan, twin));
    let opening = worth_query_ops::OpsHome::new(&world.home)
        .media_counters()
        .file_syncs();
    let editor_docs = |world: &World| {
        world
            .editor
            .pin()
            .expect("pins")
            .query(Docs)
            .expect("a page")
            .rows()
            .len()
    };
    let count = editor_docs(&world);
    let effect = match after {
        true => FaultEffect::CrashAfter,
        false => FaultEffect::CrashBefore,
    };
    let faulty = reopen(
        world,
        (plan, twin),
        Some(FaultPlan::crash_at(MediaOp::Sync, opening + 1, effect)),
    );
    let folder = faulty.ids.folders[0];
    let inserted = faulty
        .editor
        .act(Run::fresh(faulty.editor.principal(), Edit {}), |w, _| {
            let doc = w.insert(Doc { size, cost: 2 })?;
            w.relate::<FiledIn>(doc, folder)?;
            Ok(doc)
        })
        .and_then(Acted::executed);
    let world = reopen(faulty, (plan, twin), None);
    let landed = editor_docs(&world);
    match (&inserted, after, landed - count) {
        (Ok(_), _, 1) | (Err(_), false, 0) | (Err(_), true, 0 | 1) => {}
        (outcome, _, moved) => panic!(
            "an indeterminate write tore: {:?} ({effect:?}) moved {moved} docs",
            outcome.as_ref().map_err(|error| error.spec().code)
        ),
    }
    let answer = match (landed - count, inserted) {
        (1, Ok((doc, _))) => Answer::Doc(doc),
        (1, Err(_)) => match newest(&world, (plan, twin)) {
            Some(doc) => Answer::Doc(doc),
            None => panic!("a landed doc is not on the editor's page"),
        },
        (_, _) => Answer::Note("lost".into()),
    };
    (world, answer)
}

/// The doc on the editor's page the plan does not know.
fn newest(world: &World, (plan, twin): (&Plan, usize)) -> Option<worth_query_decl::EntityRef<Doc>> {
    let page = world
        .editor
        .pin()
        .expect("pins")
        .query(Docs)
        .expect("a page");
    (page.rows().iter())
        .filter_map(|row| row.id().ok())
        .find(|doc| plan.index(*doc, twin).is_none())
}
