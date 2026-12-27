//! What a refusal tells an actor about rows it may not read: the same
//! request is refused alike in homes that differ only in a partition the
//! actor holds no grant on.

use worth_authz::Ability;
use worth_home::{Home, ReplayActor, ReplayAs};
use worth_id::{EntityId, ScopeKey};
use worth_relational::{
    DriverOutcome, EntityName, Error, GroupPart, MergePosture, NameInput, NameSpec, NamingBatch,
    SplitPosture, Tx, MAIN,
};

use super::effect_ledger::{intent, provider};
use super::field_merge_vectors::lean_vector;
use super::fixture::{admit, home, principal, text, NAMES, NODE, NOTE, SCOPE};

mod names;

const LEAN: &str =
    include_str!("../../../../proofs/lean/HostSoundness/RefusalNonInterference.lean");

/// The partition no test grants the actor anything in.
const SEALED: ScopeKey = ScopeKey::__from_raw_storage(2);

fn actor(home: &Home) -> EntityId {
    let actor = principal(1);
    admit(home, actor, SCOPE, &[Ability::Read, Ability::Write]);
    actor
}

/// What a caller outside the process learns of `refused`: the code of a
/// refusal safe to return, and nothing that tells the others apart.
fn revealed<T: std::fmt::Debug>(outcome: Result<T, Error>) -> &'static str {
    let spec = outcome.expect_err("the request is refused").spec();
    match spec.s8_oracle_safe {
        true => spec.code,
        false => "withheld",
    }
}

/// Whether the commit the actor asks to revert emitted an effect, and
/// whether a provider was sent it.
#[derive(Clone, Copy, Debug)]
enum Emitted {
    Nothing,
    Pending,
    Sent,
}

/// What reverting a commit on a row of each of `scopes` tells the actor when the
/// commit `emitted` an effect.
fn reverting(scopes: &[ScopeKey], emitted: Emitted) -> &'static str {
    let home = home();
    let actor = actor(&home);
    let written = home
        .act(MAIN, |tx| {
            for &scope in scopes {
                let node = tx.create(NODE, 0, scope)?;
                tx.put(node, NOTE, vec![text("written")])?;
            }
            if !matches!(emitted, Emitted::Nothing) {
                tx.enqueue_effect(intent(1));
            }
            Ok(())
        })
        .unwrap()
        .1;
    if matches!(emitted, Emitted::Sent) {
        let driven = home.drive_effects(&provider(DriverOutcome::Completed), 10);
        assert_eq!(driven.unwrap().dispatched, 1);
    }
    let by = ReplayActor::Principal(ReplayAs {
        actor: actor.into(),
        source: MAIN,
    });
    match home.revert_commit(MAIN, written.commit().unwrap(), by, None) {
        Ok(_) => "reverted",
        refused => revealed(refused),
    }
}

#[test]
fn reverting_a_commit_on_unread_rows_never_says_whether_its_effect_was_sent() {
    for emitted in [Emitted::Nothing, Emitted::Pending, Emitted::Sent] {
        assert_eq!(reverting(&[SEALED], emitted), "withheld", "{emitted:?}");
    }
}

/// The refusal model's code for what a request told: 0 landed, 1 withheld,
/// 2 told.
fn told(revealed: &str) -> u64 {
    match revealed {
        "reverted" | "executed" => 0,
        "withheld" => 1,
        _ => 2,
    }
}

#[test]
fn a_revert_answers_as_the_refusal_model_says() {
    let answers: Vec<u64> = [&[SEALED][..], &[SEALED, SCOPE], &[SCOPE]]
        .iter()
        .flat_map(|scopes| {
            [Emitted::Nothing, Emitted::Pending, Emitted::Sent]
                .map(|emitted| told(reverting(scopes, emitted)))
        })
        .collect();
    assert_eq!(answers, lean_vector(LEAN, "revertVector"));
    assert_eq!(
        reverting(&[SCOPE], Emitted::Sent),
        "REL_EFFECT_CANNOT_REWIND"
    );
}

/// What stands behind the name and the row a batch reaches for.
#[derive(Clone, Copy, Debug)]
enum Sealed {
    /// The row holds the name.
    Named,
    /// The row holds another name; the asked one was never born.
    Renamed,
    /// The row is there, its name retired.
    Retired,
    /// The row was deleted, and its name with it.
    Deleted,
}

struct Reach {
    name: EntityName,
    row: EntityId,
    own_name: EntityName,
    own: EntityId,
    free: EntityId,
}

fn born(home: &Home, scope: ScopeKey, occurrence: &[u8]) -> (EntityId, EntityName) {
    let spec = NameSpec::new(NAMES, occurrence);
    home.act(MAIN, |tx| {
        let (node, name, _) = tx.create_named(NODE, 0, scope, &spec)?;
        Ok((node, name))
    })
    .unwrap()
    .0
}

/// What applying the batch `asks` builds tells the actor, the row and its
/// name standing in `scope`.
fn naming(
    scope: ScopeKey,
    sealed: Sealed,
    asks: fn(&mut NamingBatch<worth_relational::OfEntity>, &Reach),
) -> &'static str {
    asking(scope, sealed, |tx, reach| {
        let mut batch = NamingBatch::new();
        asks(&mut batch, reach);
        tx.name(&batch).map(drop)
    })
}

/// What the actor is told of the action `asks`, the row and its name
/// standing in `scope`.
fn asking(
    scope: ScopeKey,
    sealed: Sealed,
    asks: impl FnOnce(&mut Tx, &Reach) -> Result<(), Error>,
) -> &'static str {
    let home = home();
    let actor = actor(&home);
    let (own, own_name) = born(&home, SCOPE, b"own");
    let free = home.act(MAIN, |tx| tx.create(NODE, 0, SCOPE)).unwrap().0;
    let occurrence = match sealed {
        Sealed::Renamed => &b"another"[..],
        _ => b"sealed",
    };
    // A name is minted from its scheme and occurrence, whatever home.
    let name = born(&super::fixture::home(), SCOPE, b"sealed").1;
    let (row, held) = born(&home, scope, occurrence);
    match sealed {
        Sealed::Named | Sealed::Renamed => {}
        Sealed::Retired => {
            let mut batch = NamingBatch::new();
            batch.retire(NameInput::Existing(held));
            home.act(MAIN, |tx| tx.name(&batch)).unwrap();
        }
        Sealed::Deleted => drop(home.act(MAIN, |tx| tx.delete(row)).unwrap()),
    }
    let reach = Reach {
        name,
        row,
        own_name,
        own,
        free,
    };
    answered(&home, actor, |tx| asks(tx, &reach))
}

/// What `actor` is told of an action it runs and commits.
fn answered(
    home: &Home,
    actor: EntityId,
    asks: impl FnOnce(&mut Tx) -> Result<(), Error>,
) -> &'static str {
    let mut tx = home.begin(MAIN, Some(actor.into())).unwrap();
    let outcome = match asks(&mut tx) {
        Ok(()) => home.commit(tx).into_result().map(drop),
        Err(refused) => Err(refused),
    };
    match outcome {
        Ok(()) => "executed",
        refused => revealed(refused),
    }
}

fn told_alike(asks: fn(&mut NamingBatch<worth_relational::OfEntity>, &Reach), code: &str) {
    for sealed in [
        Sealed::Named,
        Sealed::Renamed,
        Sealed::Retired,
        Sealed::Deleted,
    ] {
        assert_eq!(naming(SEALED, sealed, asks), code, "{sealed:?}");
    }
}

#[test]
fn a_batch_over_an_unread_name_never_says_whether_it_lives() {
    let unknown = "REL_UNKNOWN_NAME";
    told_alike(
        |b, r| {
            b.retire(NameInput::Existing(r.name));
        },
        unknown,
    );
    told_alike(
        |b, r| {
            b.preserve(NameInput::Existing(r.name), r.free);
        },
        unknown,
    );
    told_alike(
        |b, r| {
            let keep = SplitPosture::KeepParent { keep: 0 };
            b.split(
                NameInput::Existing(r.name),
                keep,
                &[(0, r.own), (1, r.free)],
            );
        },
        unknown,
    );
    told_alike(
        |b, r| {
            let names = [r.own_name, r.name].map(NameInput::Existing);
            b.merge(&names, MergePosture::MintNew, r.own);
        },
        unknown,
    );
    told_alike(
        |b, r| {
            let names = [r.own_name, r.name].map(NameInput::Existing);
            b.merge(&names, MergePosture::KeepParent(names[1]), r.own);
        },
        unknown,
    );
}

#[test]
fn retiring_a_name_answers_as_the_refusal_model_says() {
    let answers: Vec<u64> = [SEALED, SCOPE]
        .iter()
        .flat_map(|&scope| {
            [Sealed::Named, Sealed::Renamed, Sealed::Retired].map(|held| {
                told(naming(scope, held, |b, r| {
                    b.retire(NameInput::Existing(r.name));
                }))
            })
        })
        .collect();
    assert_eq!(answers, lean_vector(LEAN, "nameVector"));
}

#[test]
fn a_batch_naming_an_unread_row_never_says_whether_it_holds_a_name() {
    told_alike(
        |b, r| {
            b.birth(r.row, NameSpec::new(NAMES, b"fresh"));
        },
        "withheld",
    );
    told_alike(
        |b, r| {
            b.preserve(NameInput::Existing(r.own_name), r.row);
        },
        "withheld",
    );
    told_alike(
        |b, r| {
            let keep = SplitPosture::KeepParent { keep: 0 };
            b.split(
                NameInput::Existing(r.own_name),
                keep,
                &[(0, r.own), (1, r.row)],
            );
        },
        "withheld",
    );
}

/// What the actor is told of a group over a row it may not read, live or
/// dissolved, and of a new group over that row's name.
#[test]
fn a_group_of_unread_rows_never_says_whether_it_was_dissolved() {
    let told = [false, true].map(|dissolved| {
        let home = home();
        let actor = actor(&home);
        let (_, member) = born(&home, SEALED, b"member");
        let spec = NameSpec::new(NAMES, b"group");
        let group = home.act(MAIN, |tx| tx.name_group(&spec, &[member]));
        let group = group.unwrap().0 .0;
        if dissolved {
            home.act(MAIN, |tx| tx.dissolve_group(group)).unwrap();
        }
        let part = GroupPart {
            role: 0,
            members: vec![member],
        };
        let mut tx = home.begin(MAIN, Some(actor.into())).unwrap();
        [
            revealed(tx.dissolve_group(group)),
            revealed(tx.regroup(&[group], &[part])),
            revealed(tx.name_group(&NameSpec::new(NAMES, b"other"), &[member])),
        ]
    });
    assert_eq!(told, [["REL_UNKNOWN_NAME"; 3]; 2]);
}
