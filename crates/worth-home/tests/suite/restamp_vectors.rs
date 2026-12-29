//! The Lean restamp model's conformance vector, replayed against
//! production: each single-field landing of `RestampNonInterference.lean`
//! stores the cell and clock the model records, at both doors, and tells
//! its author only what the model says each author is told.

use worth_authz::{Ability, FieldPolicy, Grant, GrantTarget, RebacPolicy, Rights};
use worth_home::{ForkNote, Home, MergeOptions, Receipt, ReplayActor};
use worth_id::{BranchId, EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{
    AspectDecl, DurabilityPolicy, Error, Reader, Resolutions, Schema, Side, MAIN,
};
use worth_store::RamDisk;

use super::field_merge_vectors::{cell, code, lean_vector};
use super::fixture::{clock, open, principal, NODE, SCOPE};

const RESTAMP: &str =
    include_str!("../../../../proofs/lean/relational/RestampNonInterference.lean");

const FIELD: SchemaAspectId = SchemaAspectId::new(1);
/// The partition of the vector's one key. Every author holds `SCOPE`.
const SEALED: ScopeKey = ScopeKey::__from_raw_storage(2);

/// The authors a row answers, with what each may do to its key.
const AUTHORS: [(u64, &[Ability]); 3] = [
    (40, &[Ability::Read, Ability::Write]),
    (41, &[Ability::Read]),
    (42, &[]),
];

fn home() -> Home {
    let schema = Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::fields(FIELD, NODE, &[FieldPolicy::Open]))
        .policy(RebacPolicy::new())
        .build()
        .expect("the schema is valid");
    let home = open(&RamDisk::new(), schema, &clock());
    home.act(MAIN, |tx| {
        let lifecycle = [Ability::Enter, Ability::Commit, Ability::Merge];
        let rows = [Ability::Read, Ability::Write];
        for (who, sealed) in AUTHORS {
            tx.set_principal(principal(who), true)?;
            let grants = [
                (&lifecycle[..], GrantTarget::Branch(MAIN)),
                (&rows[..], GrantTarget::Scope(SCOPE)),
                (sealed, GrantTarget::Scope(SEALED)),
            ];
            for (slot, (abilities, target)) in (who * 8..).zip(grants) {
                if !abilities.is_empty() {
                    let id = EntityId::new(TableId::new(91), slot, 0);
                    let rights = Rights::of(abilities);
                    tx.grant(&Grant::allow(id, principal(who), rights, target))?;
                }
            }
        }
        Ok(())
    })
    .unwrap();
    home
}

/// One commit on `branch`: a row of `SCOPE`, and `after` in `node` when it
/// differs from `before`. The row keeps either side ahead of the base.
fn commit(home: &Home, branch: BranchId, node: EntityId, (before, after): (u64, u64)) {
    home.act(branch, |tx| {
        tx.create(NODE, 0, SCOPE)?;
        match cell(after) {
            Some(fields) if before != after => tx.put(node, FIELD, fields),
            _ => Ok(()),
        }
    })
    .unwrap();
}

/// The field's code and the commit clock it was stamped at, as `branch`
/// holds them. A stamp is its clock above sixteen bits of commit phase,
/// and a field set after its row was placed is the newest of the row.
fn stored(home: &Home, branch: BranchId, node: EntityId) -> (u64, u64) {
    let view = home.view(branch, Reader::new(principal(40)), None).unwrap();
    let mut tx = home.begin(branch, None).unwrap();
    let held = code(tx.get(node, FIELD).unwrap());
    let stamp = view.stamp(node).unwrap().expect("the row stands");
    (
        held,
        if held == 0 {
            0
        } else {
            stamp.seq().get() >> 16
        },
    )
}

/// The home a row lands in: the base commit on `MAIN`, one commit on the
/// target, two on the source. So the model's base, target and source
/// clocks are three consecutive commit clocks, the first of them returned
/// last.
fn world(door: u64, [base, target, source]: [u64; 3]) -> (Home, BranchId, EntityId, u64) {
    let home = home();
    let node = home
        .act(MAIN, |tx| {
            tx.create(NODE, 0, SCOPE)?;
            tx.create(NODE, 0, SEALED)
        })
        .unwrap()
        .0;
    commit(&home, MAIN, node, (0, base));
    let origin = home.begin(MAIN, None).unwrap().commit_clock().unwrap() - 1;
    let side = match door {
        0 => home
            .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
            .unwrap(),
        _ => home.begin_gesture(MAIN, None).unwrap(),
    };
    commit(&home, MAIN, node, (base, target));
    commit(&home, side, node, (base, base));
    commit(&home, side, node, (base, source));
    (home, side, node, origin)
}

/// `who` lands `side` on `MAIN` with the row's resolution and note.
fn land(
    home: &Home,
    (door, side, node): (u64, BranchId, EntityId),
    (choice, noted): (u64, u64),
    who: u64,
) -> Result<Receipt, Error> {
    let written = noted.checked_sub(1).and_then(cell);
    let mut write = |tx: &mut worth_relational::Tx| match &written {
        Some(fields) => tx.put(node, FIELD, fields.clone()),
        None => Ok(()),
    };
    let note: Option<worth_home::CommitNote<'_>> = match noted {
        0 => None,
        _ => Some(&mut write),
    };
    if door == 1 {
        return home.adopt_gesture(side, ReplayActor::Principal(principal(who).into()), note);
    }
    let mut resolutions = Resolutions::new();
    if choice > 0 {
        let chosen = [Side::Target, Side::Source][usize::from(choice == 2)];
        resolutions.choose_aspect(node, FIELD, chosen);
    }
    let options = MergeOptions {
        actor: Some(principal(who)),
        resolutions,
        ..MergeOptions::default()
    };
    home.merge_branch(MAIN, side, &options, note)
}

/// The model's verdict code for what production answered.
fn told(answer: &Result<Receipt, Error>) -> u64 {
    match answer {
        Ok(_) => 0,
        Err(Error::MergeConflicts { conflicts: 1 }) => 1,
        Err(Error::Authz(_)) => 2,
        other => panic!("an answer the model has no name for: {other:?}"),
    }
}

#[test]
fn every_landing_stores_and_charges_what_the_lean_model_records() {
    let vector = lean_vector(RESTAMP, "restampVector");
    assert!(!vector.is_empty() && vector.len().is_multiple_of(14));
    for row in vector.chunks(14) {
        let &[door, base, target, source, choice, note, written, restamped, landed, stamp, ref verdicts @ .., _] =
            row
        else {
            unreachable!("rows are fourteen wide");
        };
        for ((who, _), &verdict) in AUTHORS.into_iter().zip(verdicts) {
            let (home, side, node, origin) = world(door, [base, target, source]);
            let before = stored(&home, MAIN, node);
            let head = home.branch(MAIN).unwrap().head();
            let answer = land(&home, (door, side, node), (choice, note), who);
            assert_eq!(told(&answer), verdict, "author {who} of {row:?}");
            if answer.is_err() {
                assert_eq!(home.branch(MAIN).unwrap().head(), head, "{row:?}");
                assert_eq!(stored(&home, MAIN, node), before, "{row:?}");
                continue;
            }
            let after = stored(&home, MAIN, node);
            let clock = after.1.checked_sub(origin).map_or(0, |since| since + 1);
            assert_eq!((after.0, clock), (landed, stamp), "{row:?}");
            let moved = after.1 != before.1;
            assert_eq!((written, restamped), charges(verdicts, moved), "{row:?}");
            // An undo, then a redo, asks its author for the landing's
            // writes alone. The first author may write every key.
            for ((rewinder, _), &charged) in AUTHORS.into_iter().zip(verdicts) {
                let undone = home.undo(
                    &home.expected_head(MAIN).unwrap(),
                    Some(principal(rewinder)),
                );
                assert_eq!(told(&undone), charged, "undo by {rewinder} of {row:?}");
                if undone.is_err() {
                    home.undo(
                        &home.expected_head(MAIN).unwrap(),
                        Some(principal(AUTHORS[0].0)),
                    )
                    .unwrap();
                }
                let redone = home
                    .expected_head(MAIN)
                    .and_then(|head| home.redo(&head, &head, Some(principal(rewinder).into())));
                assert_eq!(told(&redone), charged, "redo by {rewinder} of {row:?}");
                if redone.is_err() {
                    home.expected_head(MAIN)
                        .and_then(|head| {
                            home.redo(&head, &head, Some(principal(AUTHORS[0].0).into()))
                        })
                        .unwrap();
                }
            }
        }
    }
}

/// Whether a landed key is the author's write, or only took its clock: it
/// is a write exactly when an author who may not write it is refused.
fn charges(verdicts: &[u64], moved: bool) -> (u64, u64) {
    let written = verdicts[1] == 2;
    (u64::from(written), u64::from(moved && !written))
}
