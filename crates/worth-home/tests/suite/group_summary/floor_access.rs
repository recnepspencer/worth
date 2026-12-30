//! Class authority is decided independently of the guessed field and the
//! floor. History only discloses a child through edges present on that side.
use super::super::fixture::NAMES;
use super::floor::{protected, seeded};
use super::{
    admit, builder, clock, insert, measure, open, principal, total, view, Ability, EntityId, Error,
    Home, RamDisk, Value, BUCKET, CELL, CELLS, MAIN, OWNER, PRICE, SCOPE, SHEET, SUM,
};
use worth_authz::{Grant, GrantTarget, Rights};
use worth_home::{CommitOutcome, ForkNote, ReplayActor, ReplayAs};
use worth_relational::{
    DurabilityPolicy, EntityName, InvariantDecl, NameSelection, NameSpec, NamingScheme,
    ResolvedName,
};

fn denied(outcome: CommitOutcome) -> Error {
    match outcome {
        CommitOutcome::ProvenNoEffect(error) => error,
        other => panic!("expected refusal, got {other:?}"),
    }
}

fn unreachable(ability: Ability) -> Error {
    Error::Authz(worth_authz::Error::RowsOutOfReach {
        ability,
        branch: MAIN,
        unreachable: 1,
    })
}

#[test]
fn a_child_only_write_never_identifies_its_hidden_owner() {
    let world = |second: bool| {
        let home = open(&RamDisk::new(), protected(), &clock());
        let actor = principal(2);
        admit(&home, actor, SCOPE, &[Ability::Write]);
        let (owner, hold) = home
            .act(MAIN, |tx| {
                let first = tx.create_owner(SHEET, SCOPE)?;
                let other = tx.create_owner(SHEET, SCOPE)?;
                let owner = if second { other } else { first };
                Ok((owner, insert(tx, owner, 7, 0)?))
            })
            .unwrap()
            .0;
        let mut tx = home.begin(MAIN, Some(actor.into())).unwrap();
        tx.put(hold, PRICE, vec![Value::Int(-1)]).unwrap();
        (owner, hold, denied(home.commit(tx)))
    };
    let (first, left, a) = world(false);
    let (second, right, b) = world(true);
    assert_eq!(left, right);
    assert_ne!(first, second);
    assert_eq!(a, b);
    assert_eq!(a, unreachable(Ability::Read));
}

#[test]
fn a_blind_owner_guess_never_reaches_the_class_law() {
    let (home, owner, [_, hold, _]) = seeded(&RamDisk::new());
    let other = home
        .act(MAIN, |tx| tx.create_owner(SHEET, SCOPE))
        .unwrap()
        .0;
    let actor = principal(2);
    admit(&home, actor, SCOPE, &[]);
    let guess = |id| {
        let mut tx = home.begin(MAIN, Some(actor.into())).unwrap();
        tx.put(hold, OWNER, vec![Value::Entity(id)]).unwrap();
        denied(home.commit(tx))
    };
    let real = guess(owner);
    assert_eq!(real, guess(other));
    assert_eq!(real, unreachable(Ability::Write));
    // A writer still needs disclosure before the guessed field is compared.
    admit(&home, actor, SCOPE, &[Ability::Write]);
    assert_eq!(guess(owner), unreachable(Ability::Read));
    assert_eq!(guess(other), unreachable(Ability::Read));
    assert_eq!(total(&home, owner, 7), (3, 100));
}

fn entity_reader(home: &Home, owner: EntityId, scope: &[Ability], entity: &[Ability]) -> EntityId {
    let actor = principal(2);
    admit(home, actor, SCOPE, scope);
    home.act(MAIN, |tx| {
        tx.grant(&Grant::allow(
            principal(82),
            actor,
            Rights::of(entity),
            GrantTarget::Entity(owner),
        ))
    })
    .unwrap();
    actor
}

#[test]
fn adoption_of_a_deleted_child_uses_the_existing_owner_edge() {
    let (home, owner, [_, hold, _]) = seeded(&RamDisk::new());
    let actor = entity_reader(&home, owner, &[], &[Ability::Read, Ability::Write]);
    let gesture = home.begin_gesture(MAIN, None).unwrap();
    home.act(gesture, |tx| tx.delete(hold)).unwrap();
    home.adopt_gesture(gesture, ReplayActor::Principal(actor.into()), None)
        .unwrap();
    assert_eq!(total(&home, owner, 7), (2, 100));
}

#[test]
fn replay_of_a_birth_reads_the_child_only_where_it_exists() {
    let (home, owner, _) = seeded(&RamDisk::new());
    let actor = entity_reader(&home, owner, &[Ability::Write], &[Ability::Read]);
    let source = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let birth = home
        .act(source, |tx| insert(tx, owner, 7, 50))
        .unwrap()
        .1
        .commit()
        .unwrap();
    let by = ReplayActor::Principal(ReplayAs {
        actor: actor.into(),
        source,
    });
    let picked = home
        .cherry_pick(MAIN, birth, by, None)
        .unwrap()
        .commit()
        .unwrap();
    assert_eq!(total(&home, owner, 7), (4, 150));
    let by = ReplayActor::Principal(ReplayAs {
        actor: actor.into(),
        source: MAIN,
    });
    home.revert_commit(MAIN, picked, by, None).unwrap();
    assert_eq!(total(&home, owner, 7), (3, 100));
}

const CLUSTER: u64 = 7;

fn named_hold() -> (Home, EntityId, EntityId, EntityName) {
    let schema = builder()
        .naming(NamingScheme::new(NAMES))
        .reduction(measure("bank.cent"))
        .invariant(InvariantDecl::nonnegative("bank.pocket_floor", CELL, SUM))
        .build()
        .unwrap();
    let home = open(&RamDisk::new(), schema, &clock());
    admit(&home, principal(1), SCOPE, &[Ability::Read]);
    let owner = CELLS.owner_of(CLUSTER);
    let (hold, name) = home
        .act(MAIN, |tx| {
            tx.insert(owner, CLUSTER, SCOPE)?;
            insert(tx, owner, 7, 100)?;
            let hold = insert(tx, owner, 7, 0)?;
            let (name, _) = tx.name_entity(hold, &NameSpec::new(NAMES, b"hold"))?;
            Ok((hold, name))
        })
        .unwrap()
        .0;
    (home, owner, hold, name)
}

#[test]
fn named_deletion_adopts_without_reading_a_retired_gesture_holder() {
    let (home, owner, hold, name) = named_hold();
    let actor = entity_reader(&home, owner, &[], &[Ability::Read, Ability::Write]);
    let gesture = home.begin_gesture(MAIN, None).unwrap();
    home.act(gesture, |tx| tx.delete(hold)).unwrap();
    home.adopt_gesture(gesture, ReplayActor::Principal(actor.into()), None)
        .unwrap();
    let pin = view(&home);
    assert!(!pin.exists(hold).unwrap());
    assert!(matches!(
        pin.resolve(name, NameSelection::Exact).unwrap(),
        ResolvedName::Retired { .. }
    ));
    assert_eq!(total(&home, owner, 7), (1, 100));
}

#[test]
fn named_restoration_picks_without_reading_a_retired_parent_holder() {
    let (home, owner, hold, name) = named_hold();
    let actor = entity_reader(&home, owner, &[Ability::Write], &[Ability::Read]);
    home.act(MAIN, |tx| tx.delete(hold)).unwrap();
    let source = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let restore = home
        .act(source, |tx| {
            let (row, restored, _) =
                tx.create_named(CELL, CLUSTER, SCOPE, &NameSpec::new(NAMES, b"hold"))?;
            assert_eq!((row, restored), (hold, name));
            CELLS.adopt(tx, row, CLUSTER, SCOPE)?;
            tx.put(row, OWNER, vec![Value::Entity(owner)])?;
            tx.put(row, BUCKET, vec![Value::Int(7)])?;
            tx.put(row, PRICE, vec![Value::Int(-40)])
        })
        .unwrap()
        .1
        .commit()
        .unwrap();
    let by = ReplayActor::Principal(ReplayAs {
        actor: actor.into(),
        source,
    });
    home.cherry_pick(MAIN, restore, by, None).unwrap();
    assert_eq!(
        view(&home).resolve(name, NameSelection::Exact).unwrap(),
        ResolvedName::Exact(hold)
    );
    assert_eq!(total(&home, owner, 7), (2, 60));
}
