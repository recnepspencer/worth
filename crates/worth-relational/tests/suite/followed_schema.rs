//! A schema refuses an invariant follow it could not decide, and the rule
//! digest a branch is reconciled to names what each rule follows.

use worth_authz::FieldPolicy;
use worth_id::{SchemaAspectId, TableId};
use worth_relational::{
    AspectDecl, EdgeDirection, Error, FollowHop, InvariantDecl, InvariantFollow, InvariantScope,
    RelationDecl, Schema,
};
use worth_value::MAX_FOLLOW_HOPS;

const TASK: TableId = TableId::new(31);
const NOTE: TableId = TableId::new(32);
const CHANGE: TableId = TableId::new(33);
const STATE: SchemaAspectId = SchemaAspectId::new(1);
const MEMO: SchemaAspectId = SchemaAspectId::new(2);
const OPEN: SchemaAspectId = SchemaAspectId::new(3);
const BLOCKED_BY: u32 = 1;
const AFFECTS: u32 = 3;

/// The tables, aspects and relations of the followed-invariant suite, and
/// one rule over tasks following `follow`.
fn with_follow(followed: InvariantFollow) -> Result<Schema, Error> {
    let open = FieldPolicy::Open;
    Schema::builder()
        .table(TASK)
        .table(NOTE)
        .table(CHANGE)
        .aspect(AspectDecl::fields(STATE, TASK, &[open]))
        .aspect(AspectDecl::fields(MEMO, NOTE, &[open]))
        .aspect(AspectDecl::fields(OPEN, CHANGE, &[open]))
        .relation(RelationDecl::new(BLOCKED_BY, TASK, TASK))
        .relation(RelationDecl::new(AFFECTS, CHANGE, TASK))
        .invariant(
            InvariantDecl::new(
                ("followed", TASK),
                &[STATE],
                |changed| Ok(InvariantScope::Row(changed.entity)),
                |_, _, _| Ok(()),
            )
            .follows(followed)
            .follows(follow(BLOCKED_BY, EdgeDirection::In)),
        )
        .build()
}

fn follow(relation: u32, direction: EdgeDirection) -> InvariantFollow {
    let (table, read) = match relation {
        AFFECTS => (CHANGE, OPEN),
        _ => (TASK, STATE),
    };
    InvariantFollow {
        hops: vec![FollowHop {
            relation,
            direction,
            table,
        }],
        reads: vec![read],
    }
}

#[test]
fn a_follow_along_a_declared_relation_from_the_rule_table_builds() {
    with_follow(follow(BLOCKED_BY, EdgeDirection::Out)).unwrap();
    with_follow(follow(AFFECTS, EdgeDirection::In)).unwrap();
}

#[test]
fn a_follow_the_spine_could_not_decide_is_refused() {
    assert!(matches!(
        with_follow(follow(99, EdgeDirection::Out)),
        Err(Error::UnknownRelation(99))
    ));
    let refusals = [
        (
            follow(AFFECTS, EdgeDirection::Out),
            "from the table the path stands on",
        ),
        (follow(BLOCKED_BY, EdgeDirection::Both), "one way"),
        (follow(BLOCKED_BY, EdgeDirection::In), "one path twice"),
        (
            InvariantFollow {
                reads: vec![OPEN],
                ..follow(BLOCKED_BY, EdgeDirection::Out)
            },
            "an aspect of another table",
        ),
        (
            InvariantFollow {
                hops: vec![FollowHop {
                    relation: AFFECTS,
                    direction: EdgeDirection::In,
                    table: NOTE,
                }],
                reads: vec![MEMO],
            },
            "from the table the path stands on",
        ),
    ];
    for (follow, why) in refusals {
        match with_follow(follow) {
            Err(Error::Schema(reason)) => assert!(reason.contains(why), "{reason}"),
            other => panic!("expected a refusal naming `{why}`, got {:?}", other.err()),
        }
    }
    let unknown = InvariantFollow {
        reads: vec![SchemaAspectId::new(77)],
        ..follow(BLOCKED_BY, EdgeDirection::Out)
    };
    assert!(matches!(with_follow(unknown), Err(Error::UnknownAspect(_))));
}

#[test]
fn the_rule_digest_names_what_each_rule_follows() {
    let followed = with_follow(path(&[(BLOCKED_BY, TASK); 2]))
        .unwrap()
        .invariant_digest();
    let out = with_follow(follow(BLOCKED_BY, EdgeDirection::Out)).unwrap();
    let incoming = with_follow(follow(AFFECTS, EdgeDirection::In)).unwrap();
    assert_ne!(out.invariant_digest(), incoming.invariant_digest());
    assert_ne!(followed, out.invariant_digest());
    let again = with_follow(follow(BLOCKED_BY, EdgeDirection::Out)).unwrap();
    assert_eq!(out.invariant_digest(), again.invariant_digest());
}

/// A path of `hops` relations, each followed out, reading the task state.
fn path(hops: &[(u32, TableId)]) -> InvariantFollow {
    let hops = (hops.iter())
        .map(|(relation, table)| FollowHop {
            relation: *relation,
            direction: EdgeDirection::Out,
            table: *table,
        })
        .collect();
    InvariantFollow {
        hops,
        reads: vec![STATE],
    }
}

#[test]
fn a_path_of_one_to_four_joined_hops_builds_and_any_other_is_refused() {
    let blocked = (BLOCKED_BY, TASK);
    with_follow(path(&[blocked; MAX_FOLLOW_HOPS])).unwrap();
    let refusals = [
        (path(&[]), "1 to 4 hops"),
        (path(&[blocked; MAX_FOLLOW_HOPS + 1]), "1 to 4 hops"),
        // A change hop from a task, whose path stands on tasks.
        (
            path(&[blocked, (AFFECTS, TASK)]),
            "from the table the path stands on",
        ),
        (
            path(&[blocked, (BLOCKED_BY, CHANGE)]),
            "from the table the path stands on",
        ),
    ];
    for (follow, why) in refusals {
        match with_follow(follow) {
            Err(Error::Schema(reason)) => assert!(reason.contains(why), "{reason}"),
            other => panic!("expected a refusal naming `{why}`, got {:?}", other.err()),
        }
    }
}

#[test]
fn the_rule_digest_names_every_hop_of_a_path() {
    let once = with_follow(path(&[(BLOCKED_BY, TASK)])).unwrap();
    let twice = with_follow(path(&[(BLOCKED_BY, TASK); 2])).unwrap();
    let thrice = with_follow(path(&[(BLOCKED_BY, TASK); 3])).unwrap();
    assert_ne!(once.invariant_digest(), twice.invariant_digest());
    assert_ne!(twice.invariant_digest(), thrice.invariant_digest());
    // A one-hop rule names what it named before paths existed, so a
    // branch reconciled to it stays reconciled.
    let before_paths = [
        210, 140, 241, 30, 170, 190, 39, 246, 39, 205, 93, 26, 241, 150, 170, 4, 62, 214, 156, 191,
        120, 115, 156, 233, 255, 130, 166, 213, 16, 252, 80, 228,
    ];
    assert_eq!(once.invariant_digest().to_bytes(), before_paths);
}
