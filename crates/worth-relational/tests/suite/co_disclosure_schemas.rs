//! A schema whose policy or relation laws could disclose a class apart is
//! refused when it is built: a `via` that is not one same-scope,
//! same-cluster, non-detaching edge to the owner the policy inherits
//! through; an ownership cycle; a table declared twice; and a
//! policy rule over a disclosing ability that reads a class table's
//! relations or fields, or inherits out of a child by another relation. A
//! rule over writes alone leaves the class valid.

use worth_authz::{
    Ability, Comparison, FieldRef, Hop, HopPredicate, PathRule, RebacPolicy, RelationKind, Rights,
};
use worth_relational::{Error, RelationDecl, SchemaBuilder};
use worth_value::{DeleteRule, GraphLaw, Value};

use worth_id::{SchemaAspectId, TableId};
use worth_relational::{AspectDecl, Schema};
const SHEET: TableId = TableId::new(70);
const CELL: TableId = TableId::new(71);
const LOOSE: TableId = TableId::new(72);
const VALUE: SchemaAspectId = SchemaAspectId::new(70);
const VIA: u32 = 70;
fn tables() -> SchemaBuilder {
    Schema::builder()
        .table(SHEET)
        .table(CELL)
        .table(LOOSE)
        .aspect(AspectDecl::fields(
            VALUE,
            CELL,
            &[worth_authz::FieldPolicy::Open],
        ))
}

/// A cell -> loose relation no class declares.
const TAGGED: u32 = 71;
/// A loose -> loose relation.
const LOOSE_LINK: u32 = 72;
/// A sheet -> loose relation.
const NESTS: u32 = 73;

fn lawful() -> [GraphLaw; 3] {
    [
        GraphLaw::Cardinality {
            max_out: Some(1),
            max_in: None,
        },
        GraphLaw::SamePartition,
        GraphLaw::OnDelete(DeleteRule::Cascade),
    ]
}

fn inherited() -> RebacPolicy {
    RebacPolicy::new().inherit_through(RelationKind::new(VIA))
}

/// The world's tables with `via` declared under `laws`, the class declared
/// through it, and `policy`.
fn with_via(via: RelationDecl, policy: RebacPolicy) -> SchemaBuilder {
    let tagged = RelationDecl::new(TAGGED, CELL, LOOSE);
    let linked = RelationDecl::new(LOOSE_LINK, LOOSE, LOOSE);
    (tables().relation(via).relation(tagged).relation(linked))
        .disclosed_with(CELL, SHEET, VIA)
        .policy(policy)
}

fn via(laws: &[GraphLaw]) -> RelationDecl {
    RelationDecl::new(VIA, CELL, SHEET).laws(laws)
}

fn refused(builder: SchemaBuilder) -> bool {
    matches!(builder.build(), Err(Error::Schema(_)))
}

#[test]
fn target_ability_cannot_relax_a_disclosure_via_symmetric_or_cascade_edge() {
    let [cardinality, partition, _] = lawful();
    let owner = via(&[cardinality, partition]);
    assert!(with_via(owner.clone(), inherited()).build().is_ok());
    assert!(refused(with_via(
        owner.target_ability(Ability::Read),
        inherited()
    )));

    let link = RelationDecl::new(LOOSE_LINK, LOOSE, LOOSE).target_ability(Ability::Read);
    assert!(tables().relation(link.clone()).build().is_ok());
    for law in [GraphLaw::Symmetric, GraphLaw::OnDelete(DeleteRule::Cascade)] {
        assert!(refused(tables().relation(link.clone().law(law))));
    }
}

#[test]
fn a_via_the_policy_does_not_inherit_through_or_the_laws_do_not_hold_together_is_refused() {
    assert!(
        !refused(with_via(via(&lawful()), inherited())),
        "the lawful class"
    );
    assert!(
        refused(with_via(via(&lawful()), RebacPolicy::new())),
        "not inherited"
    );
    let [cardinality, partition, cascade] = lawful();
    let detached = GraphLaw::OnDelete(DeleteRule::Detach);
    for (laws, what) in [
        (vec![cardinality, cascade], "another cluster"),
        (
            vec![cardinality, partition, cascade, GraphLaw::CrossContext],
            "another scope",
        ),
        (
            vec![cardinality, partition, detached],
            "detached from its owner",
        ),
        (vec![partition, cascade], "many owners"),
    ] {
        assert!(refused(with_via(via(&laws), inherited())), "{what}");
    }
    let backwards = RelationDecl::new(VIA, SHEET, CELL).laws(&lawful());
    assert!(refused(with_via(backwards, inherited())), "from the owner");
}

#[test]
fn nested_ownership_is_acyclic_and_single_parent() {
    // Sheets disclosed with loose rows, through a lawful relation of their
    // own, can themselves own cells.
    let sheets = |class: SchemaBuilder| {
        let nests = RelationDecl::new(NESTS, SHEET, LOOSE).laws(&lawful());
        (class.relation(nests))
            .disclosed_with(SHEET, LOOSE, NESTS)
            .policy(inherited().inherit_through(RelationKind::new(NESTS)))
    };
    assert!(
        !refused(sheets(tables())),
        "sheets disclosed with loose rows"
    );
    let lawful_class = || with_via(via(&lawful()), inherited());
    assert!(
        !refused(sheets(lawful_class())),
        "a sheet may own cells while disclosed with a loose row"
    );
    let cycle = sheets(lawful_class())
        .relation(RelationDecl::new(TAGGED, LOOSE, CELL).laws(&lawful()))
        .disclosed_with(LOOSE, CELL, TAGGED)
        .policy(
            inherited()
                .inherit_through(RelationKind::new(NESTS))
                .inherit_through(RelationKind::new(TAGGED)),
        );
    assert!(refused(cycle));
    let twice = lawful_class().disclosed_with(CELL, LOOSE, TAGGED);
    assert!(refused(twice), "a child with two owners");
}

#[test]
fn a_rule_over_a_disclosing_ability_reading_a_class_table_is_refused_and_over_writes_kept() {
    let read = Rights::of(&[Ability::Read]);
    let write = Rights::of(&[Ability::Write]);
    let tagged = RelationKind::new(TAGGED);
    let denying = |rights| with_via(via(&lawful()), inherited().deny_on_relation(tagged, rights));
    assert!(refused(denying(read)), "a read deny over a cell's relation");
    assert!(
        !refused(denying(write)),
        "a write deny discloses every cell alike"
    );

    let pathed = |rights| {
        let rule = PathRule::allow(rights).hop(Hop::out(tagged));
        with_via(via(&lawful()), inherited().path(rule))
    };
    assert!(
        refused(pathed(read)),
        "a read path through a cell's relation"
    );
    assert!(
        !refused(pathed(write)),
        "a write path through a cell's relation"
    );

    let predicate = HopPredicate::new(FieldRef::new(VALUE, 0), Comparison::Eq, Value::Int(1));
    let rule = PathRule::allow(read).hop(Hop::out(RelationKind::new(LOOSE_LINK)).when(predicate));
    assert!(
        refused(with_via(via(&lawful()), inherited().path(rule))),
        "a read path deciding on a cell's field"
    );

    let inheriting_out = inherited().inherit_through(tagged);
    assert!(
        refused(with_via(via(&lawful()), inheriting_out)),
        "a cell inheriting by another relation"
    );
}
