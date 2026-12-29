//! A seeded fork pair after the last fault. The guest cannot distinguish
//! a private move from an absent document, including after a cold open.

use std::collections::BTreeSet;

use dst_court::Trace;
use worth_authz::BranchProtection;
use worth_home::{ForkNote, MergeOptions};
use worth_id::{BranchId, EntityId};
use worth_relational::{ConflictKind, DurabilityPolicy, Error, Resolutions, Sharing};
use worth_value::Value;

use super::super::unbounded_work;
use super::edits::{apply, apply_model, Act};
use super::model::{Branch, Key, Rows, DIR};
use super::{commit_of, recovery, Sim, DOC, GUEST, MAIN, PRIVATE, PUBLIC, TEXT};

fn commit(sim: &mut Sim, branch: BranchId, act: Act) {
    let mut rows = (**sim.model.rows(branch)).clone();
    apply_model(&mut rows, &act);
    let (_, receipt) = sim
        .home()
        .act(branch, |tx| apply(tx, &act))
        .expect("seeded write");
    sim.model
        .land(branch, commit_of(&receipt), rows, Vec::new(), None);
}

fn hidden(sim: &Sim, branch: BranchId, entity: EntityId, absent: EntityId) {
    let mut state = sim.home().begin(branch, None).expect("branch state");
    assert_eq!(state.scope_of(entity).expect("moved scope"), Some(PRIVATE));
    assert_eq!(
        state.get(entity, TEXT).expect("moved value"),
        Some(vec![Value::text("alpha")])
    );
    assert!(!state.exists(absent).expect("absent identity"));
    let view = sim.home().view(branch, GUEST, None).expect("guest view");
    assert_eq!(
        view.get(entity, TEXT).expect("hidden row"),
        view.get(absent, TEXT).expect("absent row")
    );
    let mut tx = sim
        .home()
        .begin(branch, Some(GUEST.into()))
        .expect("guest transaction");
    for id in [entity, absent] {
        assert!(matches!(tx.move_scope(id, PUBLIC), Err(Error::UnknownEntity(row)) if row == id));
    }
}

fn private_fork(sim: &mut Sim) -> BranchId {
    let fork = sim
        .home()
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .expect("private fork");
    sim.model.branches.insert(
        fork,
        Branch {
            head: sim.model.head(MAIN),
            redo: None,
            sharing: Sharing::Private,
            group: 0,
            protection: BranchProtection::open(),
        },
    );
    fork
}

pub(super) fn concurrent(sim: &mut Sim, trace: &mut Trace) {
    let main = &sim.model.branches[&MAIN];
    if main.protection != BranchProtection::open() || main.sharing != Sharing::Private {
        return;
    }
    let entity = sim.entity(DOC);
    let absent = sim.entity(DOC);
    let moving = sim.rng.chance(1, 2);
    trace.note(format_args!(
        "MoveScope {entity:?}, concurrent move={moving}"
    ));
    commit(
        sim,
        MAIN,
        Act::Insert {
            entity,
            scope: PUBLIC,
            owner: None,
            aspects: vec![(TEXT, vec![Value::text("alpha")])],
        },
    );
    let fork = private_fork(sim);
    let change = Act::MoveScope {
        entity,
        scope: PRIVATE,
    };
    commit(sim, fork, change.clone());
    let concurrent = if moving {
        change
    } else {
        Act::Put {
            entity,
            aspect: TEXT,
            fields: vec![Value::text("beta")],
        }
    };
    commit(sim, MAIN, concurrent);
    hidden(sim, fork, entity, absent);
    recovery::reopen_final(sim, trace);
    hidden(sim, fork, entity, absent);
    sim.tally.note("cold scope twins");
    let preview = sim
        .home()
        .preview_merge(MAIN, fork, &Resolutions::new(), &unbounded_work())
        .expect("merge preview");
    let merged = sim
        .home()
        .merge_branch(MAIN, fork, &MergeOptions::default(), None);
    if moving {
        assert!(preview.conflicts.is_empty());
        merged.expect("equal moves converge");
        hidden(sim, MAIN, entity, absent);
        sim.tally.note("move vs move");
    } else {
        assert_eq!(preview.conflicts.len(), 1);
        assert_eq!(preview.conflicts[0].kind(), ConflictKind::PlacementConflict);
        assert!(matches!(
            merged,
            Err(Error::MergeConflicts { conflicts: 1 })
        ));
        assert_eq!(
            sim.home().branch(MAIN).expect("target branch").head(),
            sim.model.head(MAIN)
        );
        sim.tally.note("move vs edit");
    }
}

/// Each document's only field moves between distinct clusters. An
/// incompatible placement is one conflict on the directory. In a replay
/// removing a moved document the old cluster has no field left to remove.
pub(super) fn placement_conflicts(
    bases: &[&Rows],
    target: &Rows,
    source: &Rows,
    keys: &BTreeSet<Key>,
    conflicts: &mut BTreeSet<Key>,
) {
    for &(entity, _) in keys.iter().filter(|(e, _)| e.table() == DOC) {
        let dir = (entity, DIR);
        let field = (entity, TEXT.get());
        if target.get(&dir) == source.get(&dir) {
            continue;
        }
        for base in bases {
            if !base.contains_key(&dir) {
                // Two creations at distinct placements share no field key.
                if target.contains_key(&dir) && source.contains_key(&dir) {
                    conflicts.remove(&field);
                    conflicts.insert(dir);
                }
                continue;
            }
            // Replaying a move onto a deleted target also introduces
            // the field in the destination cluster without its holder.
            if !target.contains_key(&dir) && source.get(&dir) != base.get(&dir) {
                conflicts.insert(field);
                continue;
            }
            let (moved, other) = if base.get(&dir) == target.get(&dir) {
                (source, target)
            } else {
                (target, source)
            };
            if moved.contains_key(&dir)
                && (other.get(&dir) != base.get(&dir) || other.get(&field) != base.get(&field))
            {
                conflicts.remove(&field);
                conflicts.insert(dir);
            }
        }
    }
}
