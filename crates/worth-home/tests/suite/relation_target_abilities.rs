//! Deleting either end of a catalog link cleans up the hidden end even
//! when the delete arrives through a branch movement. Restoring that
//! link is an authoring operation and must be admitted separately.

mod merge_detach;

use worth_authz::{
    Ability, AbilityId, Error as AuthzError, FieldPolicy, Grant, GrantTarget, RebacPolicy, Rights,
};
use worth_home::{ForkNote, Home, MergeOptions, ReplayActor, ReplayAs};
use worth_id::{BranchId, EntityId, ScopeKey, TableId};
use worth_relational::{
    AspectDecl, ConflictReason, DurabilityPolicy, Error, NameSpec, NamingBatch, NamingScheme,
    OfRelation, RelationDecl, RelationEdge, Schema, MAIN,
};
use worth_store::RamDisk;
use worth_value::{DeleteRule, GraphLaw};

use super::fixture::{
    admit, as_actor, clock, open, principal, text, ACTOR, LABEL, LINK, NAMES, NODE, OTHER, SCOPE,
};

const CATALOG: ScopeKey = ScopeKey::__from_raw_storage(2);
const LINK_PART: Ability = Ability::Custom(AbilityId::named("catalog", "link_part"));
const EDIT: &[Ability] = &[Ability::Read, Ability::Write];

fn shop() -> Home {
    let schema = Schema::builder()
        .table(NODE)
        .table(OTHER)
        .aspect(AspectDecl::fields(LABEL, NODE, &[FieldPolicy::Open]))
        .naming(NamingScheme::new(NAMES))
        .relation(
            RelationDecl::new(LINK, NODE, OTHER)
                .target_ability(LINK_PART)
                .laws(&[
                    GraphLaw::CrossContext,
                    GraphLaw::OnDelete(DeleteRule::Detach),
                ]),
        )
        .policy(RebacPolicy::new().with_abilities(Rights::NONE.with(LINK_PART)))
        .build()
        .unwrap();
    open(&RamDisk::new(), schema, &clock())
}

fn merger(home: &Home, scope: ScopeKey) {
    let who = principal(ACTOR);
    admit(home, who, scope, EDIT);
    home.act(MAIN, |tx| {
        tx.grant(&Grant::allow(
            EntityId::new(TableId::new(96), 1, 0),
            who,
            Rights::of(&[Ability::Merge]),
            GrantTarget::Branch(MAIN),
        ))
    })
    .unwrap();
}

fn fork(home: &Home) -> BranchId {
    home.fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap()
}

#[derive(Clone, Copy, Debug)]
enum Movement {
    Gesture,
    FastForward,
    ThreeWay,
    Pick,
    Redo,
    Reapply,
}

fn linked_shop(source: bool, links: u32, named: bool) -> (Home, EntityId, Vec<EntityId>) {
    let home = shop();
    let actor = principal(ACTOR);
    let scope = if source { SCOPE } else { CATALOG };
    merger(&home, scope);
    let grant = admit(
        &home,
        actor,
        if source { CATALOG } else { SCOPE },
        &[Ability::Read, LINK_PART],
    );
    let ((deleted, orders), _) = home
        .act(MAIN, |tx| {
            let order = tx.create(NODE, 0, SCOPE)?;
            let part = tx.create(OTHER, 0, CATALOG)?;
            let mut orders = vec![order];
            for n in 0..links {
                let from = if source || n == 0 {
                    order
                } else {
                    let extra = tx.create(NODE, 0, SCOPE)?;
                    orders.push(extra);
                    extra
                };
                let to = if !source || n == 0 {
                    part
                } else {
                    tx.create(OTHER, 0, CATALOG)?
                };
                tx.relate(LINK, from, to)?;
                if named {
                    let mut batch = NamingBatch::<OfRelation>::new();
                    batch.birth(
                        RelationEdge::new(LINK, from, to),
                        NameSpec::new(NAMES, &n.to_le_bytes()),
                    );
                    tx.name(&batch)?;
                }
            }
            tx.revoke(
                GrantTarget::Scope(if source { CATALOG } else { SCOPE }),
                grant,
            )?;
            Ok((if source { order } else { part }, orders))
        })
        .unwrap();
    (home, deleted, orders)
}

fn delete_by(movement: Movement, source: bool, links: u32, named: bool) -> Result<(), Error> {
    let (home, deleted, orders) = linked_shop(source, links, named);
    let actor = principal(ACTOR);
    let scope = if source { SCOPE } else { CATALOG };
    let branch = match movement {
        Movement::Gesture => home.begin_gesture(MAIN, None).unwrap(),
        Movement::Redo => MAIN,
        _ => fork(&home),
    };
    let mut tx = home.begin(branch, Some(actor.into())).unwrap();
    tx.delete(deleted).unwrap();
    home.commit(tx).into_result().expect("direct deletion");
    let commit = home.branch(branch).unwrap().head();
    match movement {
        Movement::Gesture => {
            home.adopt_gesture(branch, ReplayActor::Principal(actor.into()), None)?
        }
        Movement::FastForward => home.merge_branch(MAIN, branch, &as_actor(), None)?,
        Movement::ThreeWay | Movement::Reapply => {
            home.act(MAIN, |tx| tx.create(NODE, 0, scope)).unwrap();
            if matches!(movement, Movement::Reapply) {
                home.merge_branch(MAIN, branch, &MergeOptions::default(), None)
                    .unwrap();
                let merged = home.branch(MAIN).unwrap().head();
                home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
                home.reapply_undone_merge(
                    MAIN,
                    merged,
                    ReplayActor::Principal(ReplayAs {
                        actor: actor.into(),
                        source: MAIN,
                    }),
                    None,
                )?
            } else {
                home.merge_branch(MAIN, branch, &as_actor(), None)?
            }
        }
        Movement::Pick => home.cherry_pick(
            MAIN,
            commit,
            ReplayActor::Principal(ReplayAs {
                actor: actor.into(),
                source: branch,
            }),
            None,
        )?,
        Movement::Redo => {
            undo_for_redo(&home, source, links);
            home.expected_head(MAIN)
                .and_then(|head| home.redo(&head, &head, Some(actor.into())))?
        }
    };
    let mut landed = home.begin(MAIN, None).unwrap();
    assert!(landed.scope_of(deleted)?.is_none());
    for order in orders {
        assert!(landed.targets(LINK, order)?.is_empty());
    }
    Ok(())
}

// Undo authors the restored edge. The ordinary write gate reports
// unreachable sources first, then missing target visibility. Only the
// trusted setup can restore the hidden links for the redo under test.
fn undo_for_redo(home: &Home, source: bool, links: u32) {
    let head = home.branch(MAIN).unwrap().head();
    let undone = home.undo(&home.expected_head(MAIN).unwrap(), Some(principal(ACTOR)));
    if links == 0 {
        undone.unwrap();
        return;
    }
    let missing = if source {
        Ability::Read
    } else {
        Ability::Write
    };
    assert!(
        matches!(undone, Err(Error::Authz(AuthzError::RowsOutOfReach {
        ability, unreachable, ..
    })) if ability == missing && unreachable == links as usize),
        "{undone:?}"
    );
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
    home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
}

fn twins(movement: Movement) {
    let mut failures = Vec::new();
    for source in [false, true] {
        for (links, named) in [(0, false), (3, false), (1, true)] {
            if let Err(error) = delete_by(movement, source, links, named) {
                failures.push((source, links, named, error));
            }
        }
    }
    assert!(failures.is_empty(), "{movement:?}: {failures:?}");
}

#[test]
fn removing_an_unnamed_edge_conflicts_when_its_source_moves_out_of_write_reach() {
    let home = shop();
    let writer = principal(ACTOR);
    admit(&home, writer, SCOPE, EDIT);
    admit(&home, writer, CATALOG, &[Ability::Read, LINK_PART]);
    let ((from, to), _) = home
        .act(MAIN, |tx| {
            let from = tx.create(NODE, 0, SCOPE)?;
            let to = tx.create(OTHER, 0, CATALOG)?;
            tx.relate(LINK, from, to)?;
            Ok((from, to))
        })
        .unwrap();
    let remove = || {
        let mut tx = home.begin(MAIN, Some(writer.into())).unwrap();
        tx.unrelate(LINK, from, to).unwrap();
        tx
    };
    let stale = remove();
    home.act(MAIN, |tx| tx.move_scope(from, CATALOG)).unwrap();
    let head = home.branch(MAIN).unwrap().head();
    let result = home.commit(stale).into_result();
    assert!(
        matches!(result, Err(Error::Conflict(ConflictReason::ReadSetChanged))),
        "{result:?}"
    );
    assert!(matches!(
        home.commit(remove()).into_result(),
        Err(Error::Authz(AuthzError::RowsOutOfReach {
            ability: Ability::Write,
            ..
        }))
    ));
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
    assert_eq!(
        home.begin(MAIN, None).unwrap().targets(LINK, from).unwrap(),
        [to]
    );
}

#[test]
fn gesture_detaches_hidden_endpoints() {
    twins(Movement::Gesture);
}

#[test]
fn fast_forward_detaches_hidden_endpoints() {
    twins(Movement::FastForward);
}

#[test]
fn three_way_merge_detaches_hidden_endpoints() {
    twins(Movement::ThreeWay);
}

#[test]
fn cherry_pick_detaches_hidden_endpoints() {
    twins(Movement::Pick);
}

#[test]
fn reapplying_a_merge_detaches_hidden_endpoints() {
    twins(Movement::Reapply);
}

#[test]
fn redo_detaches_but_undo_cannot_recreate_hidden_links() {
    twins(Movement::Redo);
}

#[test]
fn reverting_a_delete_cannot_reattach_hidden_links() {
    for source in [false, true] {
        let (home, deleted, _) = linked_shop(source, 3, false);
        home.act(MAIN, |tx| tx.delete(deleted)).unwrap();
        let commit = home.branch(MAIN).unwrap().head();
        let by = ReplayAs {
            actor: principal(ACTOR).into(),
            source: MAIN,
        };
        let reverted = home.revert_commit(MAIN, commit, ReplayActor::Principal(by), None);
        assert!(
            matches!(
                reverted,
                Err(Error::Authz(AuthzError::RowsOutOfReach {
                    ability: Ability::Read,
                    ..
                }))
            ),
            "{reverted:?}"
        );
        assert_eq!(home.branch(MAIN).unwrap().head(), commit);
    }
}

fn refused_merge(linked: bool, suspended: bool) -> AuthzError {
    let home = shop();
    let ((order, part), _) = home
        .act(MAIN, |tx| {
            let order = tx.create(NODE, 0, SCOPE)?;
            tx.put(order, LABEL, vec![text("original")])?;
            Ok((order, tx.create(OTHER, 0, CATALOG)?))
        })
        .unwrap();
    let secret = fork(&home);
    home.act(secret, |tx| {
        if linked {
            tx.relate(LINK, order, part)
        } else {
            tx.put(order, LABEL, vec![text("edited")])
        }
    })
    .unwrap();
    // Registered after the fork, so there is no entry grant on secret.
    merger(&home, SCOPE);
    if suspended {
        home.act(MAIN, |tx| tx.set_principal(principal(ACTOR), false))
            .unwrap();
    }
    let before = home.branch(MAIN).unwrap().head();
    let result = home.merge_branch(MAIN, secret, &as_actor(), None);
    assert_eq!(home.branch(MAIN).unwrap().head(), before);
    let Err(Error::Authz(error)) = result else {
        panic!("{result:?}")
    };
    error
}

#[test]
fn source_entry_precedes_target_disclosure() {
    let plain = refused_merge(false, false);
    assert!(
        matches!(
            plain,
            AuthzError::MissingRight {
                ability: Ability::Enter,
                ..
            }
        ),
        "{plain:?}"
    );
    assert_eq!(refused_merge(true, false), plain);
}

#[test]
fn suspension_precedes_target_disclosure() {
    let plain = refused_merge(false, true);
    assert!(
        matches!(plain, AuthzError::PrincipalInactive { .. }),
        "{plain:?}"
    );
    assert_eq!(refused_merge(true, true), plain);
}
