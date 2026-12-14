//! What minting, following and splitting a name tells an actor about the
//! unread row that holds it.

use worth_relational::{NamingScheme, Schema};
use worth_store::RamDisk;
use worth_value::WorthBinaryValue;

use super::super::fixture::{clock, open};
use super::*;

const EVERY: [Sealed; 4] = [
    Sealed::Named,
    Sealed::Renamed,
    Sealed::Retired,
    Sealed::Deleted,
];

/// Names are unique across scopes, so the actor learns that a name it mints
/// is taken, and nothing of the row that holds it or whether it lives.
#[test]
fn minting_a_name_an_unread_row_holds_says_only_that_it_is_withheld() {
    let spec = || NameSpec::new(NAMES, b"sealed");
    let expected = ["withheld", "executed", "withheld", "withheld"];
    let created = EVERY.map(|sealed| {
        asking(SEALED, sealed, |tx, _| {
            tx.create_named(NODE, 0, SCOPE, &spec()).map(drop)
        })
    });
    assert_eq!(created, expected);
    let named = EVERY.map(|sealed| {
        asking(SEALED, sealed, |tx, reach| {
            tx.name_entity(reach.free, &spec()).map(drop)
        })
    });
    assert_eq!(named, expected);
}

#[test]
fn minting_a_name_answers_as_the_refusal_model_says() {
    let answers: Vec<u64> = [SEALED, SCOPE]
        .iter()
        .flat_map(|&scope| {
            [Sealed::Named, Sealed::Renamed, Sealed::Retired].map(|held| {
                told(naming(scope, held, |b, r| {
                    b.birth(r.free, NameSpec::new(NAMES, b"sealed"));
                }))
            })
        })
        .collect();
    assert_eq!(answers, lean_vector(LEAN, "mintVector"));
}

#[test]
fn the_lineage_of_an_unread_name_never_says_whether_it_lives() {
    let lineage =
        |scope, sealed| asking(scope, sealed, |tx, reach| tx.lineage(reach.name).map(drop));
    let hidden = EVERY.map(|sealed| lineage(SEALED, sealed));
    assert_eq!(hidden, ["REL_UNKNOWN_NAME"; 4]);
    let shown = EVERY.map(|sealed| lineage(SCOPE, sealed));
    let read = "executed";
    assert_eq!(shown, [read, "REL_UNKNOWN_NAME", read, read]);
}

/// Rows whose names split by a typed role.
fn parts() -> NamingScheme {
    let roles = vec![(SIDE, u64::FINGERPRINT)];
    NamingScheme::entity("twins", "parts", 1, "sides", NODE, roles)
}

const SIDE: u16 = 1;

/// What stands on a row the split reaches for.
#[derive(Clone, Copy, Debug)]
enum Held {
    Nothing,
    Name,
    /// Split into two rows beside it.
    Split,
    /// Deleted, and its name with it.
    Deleted,
}

fn parts_home() -> Home {
    let schema = Schema::builder().table(NODE).naming(parts()).build();
    open(&RamDisk::new(), schema.unwrap(), &clock())
}

fn born_part(home: &Home, scope: ScopeKey, key: &[u8]) -> (EntityId, EntityName) {
    let spec = NameSpec::new(parts().id(), key);
    let minted = home.act(MAIN, |tx| tx.create_named(NODE, 0, scope, &spec));
    let (row, name, _) = minted.unwrap().0;
    (row, name)
}

fn standing(home: &Home, (scope, held): (ScopeKey, Held), key: &[u8]) -> EntityId {
    if matches!(held, Held::Nothing) {
        return home.act(MAIN, |tx| tx.create(NODE, 0, scope)).unwrap().0;
    }
    let (row, name) = born_part(home, scope, key);
    home.act(MAIN, |tx| match held {
        Held::Nothing | Held::Name => Ok(()),
        Held::Split => {
            let sides = [tx.create(NODE, 0, scope)?, tx.create(NODE, 0, scope)?];
            let sides = [(&1_u64, sides[0]), (&2, sides[1])];
            tx.split_entity(name, parts().id(), SIDE, &sides).map(drop)
        }
        Held::Deleted => tx.delete(row).map(drop),
    })
    .unwrap();
    row
}

/// What splitting the name of `parent` over two rows, the second `part`,
/// tells an actor that writes the sealed partition and reads none of it.
fn splitting(parent: (ScopeKey, Held), part: (ScopeKey, Held)) -> &'static str {
    let home = parts_home();
    let actor = actor(&home);
    admit(&home, actor, SEALED, &[Ability::Write]);
    standing(&home, parent, b"parent");
    let first = standing(&home, (SCOPE, Held::Nothing), b"first");
    let second = standing(&home, part, b"part");
    // A name is minted from its scheme and occurrence, whatever home.
    let name = born_part(&parts_home(), SCOPE, b"parent").1;
    answered(&home, actor, |tx| {
        let sides = [(&1_u64, first), (&2, second)];
        tx.split_entity(name, parts().id(), SIDE, &sides).map(drop)
    })
}

#[test]
fn splitting_an_unread_name_never_says_whether_it_lives() {
    let every = [Held::Nothing, Held::Name, Held::Split, Held::Deleted];
    let free = (SCOPE, Held::Nothing);
    let hidden = every.map(|held| splitting((SEALED, held), free));
    assert_eq!(hidden, ["REL_UNKNOWN_NAME"; 4]);
    assert_eq!(splitting((SCOPE, Held::Name), free), "executed");
}

#[test]
fn splitting_over_an_unread_row_never_says_whether_it_holds_a_name() {
    let every = [Held::Nothing, Held::Name, Held::Split, Held::Deleted];
    let parent = (SCOPE, Held::Name);
    let hidden = every.map(|held| splitting(parent, (SEALED, held)));
    assert_eq!(hidden, ["withheld"; 4]);
    assert_eq!(splitting(parent, (SCOPE, Held::Name)), "REL_NAMING");
}

/// An actor that writes a partition it may not read still names the rows it
/// creates there: nothing it is told is of a row that stood before.
#[test]
fn an_actor_names_and_splits_the_rows_it_creates_where_it_may_only_write() {
    let home = parts_home();
    let actor = actor(&home);
    admit(&home, actor, SEALED, &[Ability::Write]);
    let spec = NameSpec::new(parts().id(), b"parent");
    let named = answered(&home, actor, |tx| {
        tx.create_named(NODE, 0, SEALED, &spec).map(drop)
    });
    assert_eq!(named, "executed");
    let spec = NameSpec::new(parts().id(), b"whole");
    let split = answered(&home, actor, |tx| {
        let name = tx.create_named(NODE, 0, SEALED, &spec)?.1;
        let first = tx.create(NODE, 0, SEALED)?;
        let second = tx.create(NODE, 0, SCOPE)?;
        assert!(tx.lineage(name)?.is_live());
        let sides = [(&1_u64, first), (&2, second)];
        tx.split_entity(name, parts().id(), SIDE, &sides).map(drop)
    });
    assert_eq!(split, "executed");
}

/// A row an action moves out of its actor's sight is an unread row to the
/// rest of that action: it and its name answer as hidden ones do, at once.
#[test]
fn an_actor_cannot_split_a_name_over_a_row_it_moved_out_of_its_sight() {
    let moved = |hide_parent: bool, hide_part: bool| {
        let home = parts_home();
        let actor = actor(&home);
        admit(&home, actor, SEALED, &[Ability::Write]);
        let (parent, name) = born_part(&home, SCOPE, b"parent");
        let part = standing(&home, (SCOPE, Held::Nothing), b"part");
        let other = standing(&home, (SCOPE, Held::Nothing), b"other");
        let mut split = None;
        answered(&home, actor, |tx| {
            for (row, hide) in [(parent, hide_parent), (part, hide_part)] {
                if hide {
                    tx.move_scope(row, SEALED)?;
                }
            }
            let sides = [(&1_u64, part), (&2, other)];
            split = Some(tx.split_entity(name, parts().id(), SIDE, &sides));
            Ok(())
        });
        split.unwrap().map(drop)
    };
    assert!(moved(false, false).is_ok());
    let hidden = moved(true, false);
    assert!(matches!(hidden, Err(Error::UnknownName(_))), "{hidden:?}");
    let hidden = moved(false, true);
    assert!(matches!(hidden, Err(Error::UnknownEntity(_))), "{hidden:?}");
}
