//! A merge lands only rows the actor could write on the target itself:
//! merge on the target and enter on the source open the gate, every row and
//! edge the merge writes on the target — the far end of an edge it settles
//! away included — must be writable there, and every row it carries must be
//! readable on the source as the source holds its facts. A replay carries
//! rows out of its source the same way. Rights on a branch never stand in
//! for rights on its rows, and a refused merge lands nothing.

use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_home::{Home, MergeOptions, ReplayActor, ReplayAs};
use worth_id::{BranchId, EntityId, ScopeKey, TableId};
use worth_relational::{Error, Resolutions, Side, MAIN};
use worth_value::Value;

use super::fixture::unbounded_work;
use super::fixture::{
    as_actor, home, labelled, lifecycle, on, principal, shared_main_with_fork, text, ACTOR, LABEL,
    LINK, NODE, OWNS, SCOPE,
};

/// A partition the actor holds no row grant on.
const FOREIGN: ScopeKey = ScopeKey::__from_raw_storage(2);

fn label_of(home: &Home, node: EntityId) -> Option<Vec<Value>> {
    home.begin(MAIN, None).unwrap().get(node, LABEL).unwrap()
}

fn exists(home: &Home, node: EntityId) -> bool {
    home.begin(MAIN, None).unwrap().exists(node).unwrap()
}

fn foreign_node(home: &Home, name: &str) -> EntityId {
    home.act(MAIN, |tx| {
        let node = tx.create(NODE, 0, FOREIGN)?;
        tx.put(node, LABEL, vec![text(name), Value::Int(1)])?;
        Ok(node)
    })
    .unwrap()
    .0
}

/// Every right on `MAIN` itself, which must not admit any row.
fn all_branch_rights(home: &Home) {
    let rights = Rights::of(&[Ability::Read, Ability::Write]).union(Rights::BRANCH_LIFECYCLE);
    home.act(MAIN, |tx| {
        tx.grant(&Grant::allow(
            EntityId::new(TableId::new(97), 1, 0),
            principal(ACTOR),
            rights,
            GrantTarget::Branch(MAIN),
        ))
    })
    .unwrap();
}

fn refused(outcome: Result<worth_home::Receipt, Error>) -> bool {
    matches!(outcome, Err(Error::Authz(_)))
}

/// Whether `outcome` refused `ability` on rows out of reach on `branch`.
fn out_of_reach(
    outcome: Result<worth_home::Receipt, Error>,
    ability: Ability,
    branch: BranchId,
) -> bool {
    matches!(
        outcome,
        Err(Error::Authz(worth_authz::Error::RowsOutOfReach { ability: refused, branch: on, .. }))
            if refused == ability && on == branch
    )
}

fn denies_actor(home: &Home, slot: u64, ability: Ability, target: GrantTarget) {
    home.act(MAIN, |tx| {
        tx.grant(&Grant::deny(
            EntityId::new(TableId::new(97), slot, 0),
            principal(ACTOR),
            Rights::of(&[ability]),
            target,
        ))
    })
    .unwrap();
}

#[test]
fn a_merge_of_rows_the_actor_may_write_lands_beside_target_edits() {
    let home = home();
    let base = labelled(&home, "base", 1);
    let fork = shared_main_with_fork(&home);
    let ours = on(&home, MAIN, "ours");
    home.act(fork, |tx| {
        tx.put(base, LABEL, vec![text("theirs"), Value::Int(2)])
    })
    .unwrap();
    home.merge_branch(MAIN, fork, &as_actor(), None).unwrap();
    assert_eq!(label_of(&home, base).unwrap()[0], text("theirs"));
    assert!(label_of(&home, ours).is_some());
}

#[test]
fn a_merge_editing_a_row_the_actor_may_not_write_lands_nothing() {
    let home = home();
    let foreign = foreign_node(&home, "foreign");
    let fork = shared_main_with_fork(&home);
    all_branch_rights(&home);
    let inside = on(&home, fork, "inside");
    home.act(fork, |tx| {
        tx.put(foreign, LABEL, vec![text("taken"), Value::Int(9)])
    })
    .unwrap();
    let head = home.branch(MAIN).unwrap().head();
    assert!(refused(home.merge_branch(MAIN, fork, &as_actor(), None)));
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
    assert_eq!(label_of(&home, foreign).unwrap()[0], text("foreign"));
    assert!(!exists(&home, inside), "nothing of the merge lands");
}

#[test]
fn a_merge_adding_an_inheriting_edge_between_rows_the_actor_may_not_write_lands_nothing() {
    let home = home();
    let (owner, owned) = (foreign_node(&home, "owner"), foreign_node(&home, "owned"));
    let fork = shared_main_with_fork(&home);
    all_branch_rights(&home);
    let inside = on(&home, fork, "inside");
    // Under the suite policy what `owned` is owned by through `OWNS` passes
    // its grants down, so the edge changes what both ends disclose.
    home.act(fork, |tx| tx.relate(OWNS, owned, owner)).unwrap();
    let head = home.branch(MAIN).unwrap().head();
    assert!(refused(home.merge_branch(MAIN, fork, &as_actor(), None)));
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
    assert!(!exists(&home, inside), "nothing of the merge lands");
    let targets = home
        .begin(MAIN, None)
        .unwrap()
        .targets(OWNS, owned)
        .unwrap();
    assert!(targets.is_empty());
}

#[test]
fn a_merge_settling_away_a_deleted_entitys_edge_needs_write_on_its_far_end() {
    let home = home();
    let (owner, inside) = (labelled(&home, "owner", 1), labelled(&home, "inside", 1));
    let fork = shared_main_with_fork(&home);
    denies_actor(&home, 3, Ability::Write, GrantTarget::Entity(owner));
    // The target links the entity the source deletes to a row the actor
    // may not write; taking the source's side removes the edge, both ends.
    home.act(MAIN, |tx| tx.relate(LINK, inside, owner)).unwrap();
    home.act(fork, |tx| tx.delete(inside).map(drop)).unwrap();
    let preview = home
        .preview_merge(MAIN, fork, &Resolutions::new(), &unbounded_work())
        .unwrap();
    let mut resolutions = Resolutions::new();
    for conflict in &preview.conflicts {
        resolutions.choose(conflict, Side::Source);
    }
    let options = MergeOptions {
        resolutions,
        ..as_actor()
    };
    let merged = home.merge_branch(MAIN, fork, &options, None);
    assert!(out_of_reach(merged, Ability::Write, MAIN));
    let linked = home
        .begin(MAIN, None)
        .unwrap()
        .targets(LINK, inside)
        .unwrap();
    assert_eq!(linked, vec![owner], "nothing of the merge lands");
}

#[test]
fn a_merge_reads_its_rows_as_the_source_holds_them() {
    let home = home();
    let (owner, inside) = (labelled(&home, "owner", 1), labelled(&home, "inside", 1));
    home.act(MAIN, |tx| tx.relate(OWNS, inside, owner)).unwrap();
    let fork = shared_main_with_fork(&home);
    // A deny on the owner reaches `inside` through the edge, which only the
    // source still has: the target dropped it after the fork.
    denies_actor(&home, 3, Ability::Read, GrantTarget::Entity(owner));
    home.act(MAIN, |tx| tx.unrelate(OWNS, inside, owner))
        .unwrap();
    home.act(fork, |tx| {
        tx.put(inside, LABEL, vec![text("hidden"), Value::Int(2)])
    })
    .unwrap();
    let merged = home.merge_branch(MAIN, fork, &as_actor(), None);
    assert!(out_of_reach(merged, Ability::Read, fork));
    assert_eq!(label_of(&home, inside).unwrap()[0], text("inside"));
}

#[test]
fn a_cherry_pick_never_tells_its_actor_of_a_conflict_on_a_row_it_may_not_read_on_the_target() {
    let home = home();
    let node = labelled(&home, "base", 1);
    let fork = shared_main_with_fork(&home);
    home.act(MAIN, |tx| lifecycle(tx, principal(ACTOR), MAIN))
        .unwrap();
    let edit = home
        .act(fork, |tx| {
            tx.put(node, LABEL, vec![text("fork"), Value::Int(2)])
        })
        .unwrap()
        .1
        .commit()
        .unwrap();
    home.act(MAIN, |tx| {
        tx.put(node, LABEL, vec![text("main"), Value::Int(3)])?;
        tx.move_scope(node, FOREIGN)
    })
    .unwrap();
    let by = ReplayAs {
        actor: principal(ACTOR).into(),
        source: fork,
    };
    let picked = home.cherry_pick(MAIN, edit, ReplayActor::Principal(by), None);
    assert!(out_of_reach(picked, Ability::Read, MAIN));
    let trusted = home.cherry_pick(MAIN, edit, ReplayActor::System, None);
    assert!(
        matches!(trusted, Err(Error::MergeConflicts { conflicts: 1 })),
        "{trusted:?}"
    );
}

#[test]
fn a_cherry_pick_of_rows_the_actor_may_not_read_on_the_source_lands_nothing() {
    let home = home();
    let node = labelled(&home, "base", 1);
    let fork = shared_main_with_fork(&home);
    home.act(MAIN, |tx| lifecycle(tx, principal(ACTOR), MAIN))
        .unwrap();
    denies_actor(&home, 4, Ability::Read, GrantTarget::Branch(fork));
    let edit = home
        .act(fork, |tx| {
            tx.put(node, LABEL, vec![text("hidden"), Value::Int(2)])
        })
        .unwrap()
        .1
        .commit()
        .unwrap();
    let by = ReplayAs {
        actor: principal(ACTOR).into(),
        source: fork,
    };
    let picked = home.cherry_pick(MAIN, edit, ReplayActor::Principal(by), None);
    assert!(out_of_reach(picked, Ability::Read, fork));
    assert_eq!(label_of(&home, node).unwrap()[0], text("base"));
}

/// Picks onto `MAIN` an edit of `seen` and of `hidden`, naming it `name`,
/// after `MAIN` put `hidden` under an owner the actor is denied, out of its
/// sight there without changing `hidden`'s own rows, and, by `world`,
/// changed `seen`, `hidden`, or both, then ran `setup`.
fn pick_beside_hidden(
    world: (bool, bool),
    name: &str,
    setup: impl FnOnce(&mut worth_relational::Tx) -> Result<(), Error>,
) -> Result<worth_home::Receipt, Error> {
    let home = home();
    let seen = labelled(&home, "seen", 1);
    let hidden = labelled(&home, "hidden", 1);
    let warden = labelled(&home, "warden", 1);
    let fork = shared_main_with_fork(&home);
    home.act(MAIN, |tx| lifecycle(tx, principal(ACTOR), MAIN))
        .unwrap();
    for (slot, ability) in [(5, Ability::Read), (6, Ability::Write)] {
        denies_actor(&home, slot, ability, GrantTarget::Entity(warden));
    }
    let edit = home
        .act(fork, |tx| {
            tx.put(seen, LABEL, vec![text("fork seen"), Value::Int(2)])?;
            tx.put(hidden, LABEL, vec![text(name), Value::Int(2)])
        })
        .unwrap()
        .1
        .commit()
        .unwrap();
    home.act(MAIN, |tx| {
        if world.0 {
            tx.put(seen, LABEL, vec![text("main seen"), Value::Int(3)])?;
        }
        if world.1 {
            tx.put(hidden, LABEL, vec![text("main hidden"), Value::Int(3)])?;
        }
        setup(tx)?;
        tx.relate(OWNS, hidden, warden)
    })
    .unwrap();
    let by = ReplayAs {
        actor: principal(ACTOR).into(),
        source: fork,
    };
    home.cherry_pick(MAIN, edit, ReplayActor::Principal(by), None)
}

/// S8: beside a conflict the actor sees, whether the target also changed a
/// row out of its sight since never shows in the refused pick.
#[test]
fn a_cherry_pick_is_refused_alike_whether_or_not_a_hidden_row_conflicts() {
    let refusals: Vec<String> = [false, true]
        .into_iter()
        .map(|hidden_changed| {
            let picked = pick_beside_hidden((true, hidden_changed), "fork hidden", |_| Ok(()));
            let shown = format!("{picked:?}");
            assert!(out_of_reach(picked, Ability::Read, MAIN), "{shown}");
            shown
        })
        .collect();
    assert_eq!(refusals[0], refusals[1]);
}

/// A row out of the actor's sight on `MAIN`, holding `taken`.
fn hidden_holder(tx: &mut worth_relational::Tx) -> Result<(), Error> {
    let rights = Rights::of(&[Ability::Read, Ability::Write]);
    let (holder, keeper) = (tx.create(NODE, 0, SCOPE)?, tx.create(NODE, 0, SCOPE)?);
    let id = EntityId::new(TableId::new(97), 7, 0);
    tx.grant(&Grant::deny(
        id,
        principal(ACTOR),
        rights,
        GrantTarget::Entity(keeper),
    ))?;
    tx.put(holder, LABEL, vec![text("taken"), Value::Int(1)])?;
    tx.relate(OWNS, holder, keeper)
}

/// S8: a name the pick writes that a row out of sight already holds is
/// never told as a broken law, only as rows the pick may not reach; beside
/// a conflict the actor sees, the refusal is the same whoever holds it.
#[test]
fn a_cherry_pick_is_refused_alike_whether_or_not_a_hidden_row_holds_its_name() {
    for seen_changed in [false, true] {
        let refusals: Vec<String> = [false, true]
            .into_iter()
            .map(|claimed| {
                let setup = |tx: &mut worth_relational::Tx| match claimed {
                    true => hidden_holder(tx),
                    false => Ok(()),
                };
                let picked = pick_beside_hidden((seen_changed, false), "taken", setup);
                let shown = format!("{picked:?}");
                assert!(
                    matches!(
                        picked,
                        Err(Error::Authz(worth_authz::Error::RowsOutOfReach {
                            branch: MAIN,
                            ..
                        }))
                    ),
                    "{shown}"
                );
                shown
            })
            .collect();
        if seen_changed {
            assert_eq!(refusals[0], refusals[1]);
        }
    }
}
