//! A landing that collides on a home-wide unique value names the row it
//! lands, never the row already holding the value. The holder may stand in
//! a partition the actor cannot read, and the refusal must read the same
//! whatever its identity is and whether or not the actor may see it.

use worth_authz::{Ability, FieldPolicy, RebacPolicy};
use worth_home::{ForkNote, Home, ReplayActor};
use worth_id::{BranchId, EntityId, ScopeKey};
use worth_relational::{AspectDecl, DurabilityPolicy, Error, Schema, UniqueDecl, MAIN};
use worth_store::RamDisk;
use worth_value::{GraphBreach, Value};

use super::fixture::{
    admit, as_actor, clock, open, principal, shared_main_with_fork, text, ACTOR, LABEL, NODE, SCOPE,
};

/// A partition the actor holds no row grant on.
const SEALED: ScopeKey = ScopeKey::__from_raw_storage(2);

/// The row the actor lands, between the two identities a holder takes.
const LANDED: EntityId = EntityId::new(NODE, 50, 0);

fn home_with_unique_names() -> Home {
    let open_field = FieldPolicy::Open;
    let schema = Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::fields(LABEL, NODE, &[open_field, open_field]))
        .unique(UniqueDecl::new(LABEL, 0).global())
        .policy(RebacPolicy::new())
        .build()
        .expect("the schema is valid");
    open(&RamDisk::new(), schema, &clock())
}

fn place(home: &Home, branch: BranchId, (node, scope): (EntityId, ScopeKey), name: &str) {
    home.act(branch, |tx| {
        tx.insert(node, 0, scope)?;
        tx.put(node, LABEL, vec![text(name), Value::Int(1)])
    })
    .unwrap();
}

#[derive(Clone, Copy, Debug)]
enum Landing {
    Merge,
    Adoption,
}

/// The row a landing of `LANDED` names when `holder` took its value on
/// `MAIN` after the two histories parted.
fn named_by_collision(landing: Landing, holder: (EntityId, ScopeKey)) -> EntityId {
    let home = home_with_unique_names();
    let actor = principal(ACTOR);
    let fork = shared_main_with_fork(&home);
    admit(&home, actor, SCOPE, &[Ability::Read, Ability::Write]);
    let side = match landing {
        Landing::Merge => fork,
        Landing::Adoption => home.begin_gesture(MAIN, None).unwrap(),
    };
    place(&home, side, (LANDED, SCOPE), "taken");
    place(&home, MAIN, holder, "taken");
    let head = home.branch(MAIN).unwrap().head();
    let refused = match landing {
        Landing::Merge => home.merge_branch(MAIN, side, &as_actor(), None),
        Landing::Adoption => home.adopt_gesture(side, ReplayActor::Principal(actor.into()), None),
    };
    assert_eq!(home.branch(MAIN).unwrap().head(), head, "nothing lands");
    match refused {
        Err(Error::Law {
            law: GraphBreach::Uniqueness,
            entity,
        }) => entity,
        other => panic!("{landing:?} beside {holder:?}: {other:?}"),
    }
}

fn names_only_the_landed_row(landing: Landing) {
    for slot in [10, 90] {
        for scope in [SCOPE, SEALED] {
            let holder = (EntityId::new(NODE, slot, 0), scope);
            assert_eq!(
                named_by_collision(landing, holder),
                LANDED,
                "{landing:?} beside a holder {holder:?}"
            );
        }
    }
}

#[test]
fn a_merge_colliding_on_a_unique_value_never_names_its_holder() {
    names_only_the_landed_row(Landing::Merge);
}

#[test]
fn an_adoption_colliding_on_a_unique_value_never_names_its_holder() {
    names_only_the_landed_row(Landing::Adoption);
}

/// Claims that were never retaken still guard their values afterwards, and
/// still move with the rows that hold them.
#[test]
fn a_landing_leaves_the_claims_it_passes_over_in_force() {
    let home = home_with_unique_names();
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let standing = EntityId::new(NODE, 90, 0);
    place(&home, fork, (LANDED, SCOPE), "landed");
    place(&home, MAIN, (standing, SEALED), "standing");
    home.merge_branch(MAIN, fork, &Default::default(), None)
        .unwrap();
    let claim = |name: &str| {
        home.act(MAIN, |tx| {
            let node = tx.create(NODE, 0, SCOPE)?;
            tx.put(node, LABEL, vec![text(name), Value::Int(1)])
        })
    };
    for held in ["standing", "landed"] {
        let refused = claim(held);
        assert!(
            matches!(
                refused,
                Err(Error::Law {
                    law: GraphBreach::Uniqueness,
                    ..
                })
            ),
            "{held:?} is still held: {refused:?}"
        );
    }
    home.act(MAIN, |tx| tx.delete(standing)).unwrap();
    claim("standing").unwrap();
}
