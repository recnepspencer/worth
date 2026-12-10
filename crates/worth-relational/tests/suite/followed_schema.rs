//! A schema refuses an invariant follow it could not decide, and the rule
//! digest a branch is reconciled to names what each rule follows.

use worth_authz::FieldPolicy;
use worth_id::SchemaAspectId;
use worth_relational::{
    AspectDecl, Error, InvariantDecl, InvariantFollow, InvariantScope, RelationDecl, Schema,
    WalkDirection,
};

use super::followed_invariants::{
    schema, Decided, AFFECTS, BLOCKED_BY, CHANGE, MEMO, NOTE, OPEN, STATE, TASK,
};

/// The tables, aspects and relations of the followed-invariant suite, and
/// one rule over tasks following `follow`.
fn with_follow(follow: InvariantFollow) -> Result<Schema, Error> {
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
                |_, _| Ok(()),
            )
            .follows(follow.clone())
            .follows(InvariantFollow {
                relation: BLOCKED_BY,
                direction: WalkDirection::In,
                table: TASK,
                reads: vec![STATE],
            }),
        )
        .build()
}

fn follow(relation: u32, direction: WalkDirection) -> InvariantFollow {
    let (table, read) = match relation {
        AFFECTS => (CHANGE, OPEN),
        _ => (TASK, STATE),
    };
    InvariantFollow {
        relation,
        direction,
        table,
        reads: vec![read],
    }
}

#[test]
fn a_follow_along_a_declared_relation_from_the_rule_table_builds() {
    with_follow(follow(BLOCKED_BY, WalkDirection::Out)).unwrap();
    with_follow(follow(AFFECTS, WalkDirection::In)).unwrap();
}

#[test]
fn a_follow_the_spine_could_not_decide_is_refused() {
    assert!(matches!(
        with_follow(follow(99, WalkDirection::Out)),
        Err(Error::UnknownRelation(99))
    ));
    let refusals = [
        (follow(AFFECTS, WalkDirection::Out), "from its own table"),
        (follow(BLOCKED_BY, WalkDirection::Both), "one way"),
        (follow(BLOCKED_BY, WalkDirection::In), "the same way twice"),
        (
            InvariantFollow {
                reads: vec![OPEN],
                ..follow(BLOCKED_BY, WalkDirection::Out)
            },
            "an aspect of another table",
        ),
        (
            InvariantFollow {
                table: NOTE,
                reads: vec![MEMO],
                ..follow(AFFECTS, WalkDirection::In)
            },
            "from its own table",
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
        ..follow(BLOCKED_BY, WalkDirection::Out)
    };
    assert!(matches!(with_follow(unknown), Err(Error::UnknownAspect(_))));
}

#[test]
fn the_rule_digest_names_what_each_rule_follows() {
    let followed = schema(&Decided::default()).invariant_digest();
    let out = with_follow(follow(BLOCKED_BY, WalkDirection::Out)).unwrap();
    let incoming = with_follow(follow(AFFECTS, WalkDirection::In)).unwrap();
    assert_ne!(out.invariant_digest(), incoming.invariant_digest());
    assert_ne!(followed, out.invariant_digest());
    let again = with_follow(follow(BLOCKED_BY, WalkDirection::Out)).unwrap();
    assert_eq!(out.invariant_digest(), again.invariant_digest());
}
