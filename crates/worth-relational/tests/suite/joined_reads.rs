//! A join is admitted only if open fields decide its pairs, one policy
//! covers its payload, and what it reads through a link was released.

use std::collections::BTreeSet;

use worth_authz::FieldPolicy;
use worth_id::{SchemaAspectId, TableId};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, Error, IndexDecl, LinkedInput, PairEnd, PairInputs,
    RelationDecl, Schema,
};
use worth_value::GraphLaw;

use super::stored_value_conformance::lean_vector;

const PART: TableId = TableId::new(41);
const RECIPE: TableId = TableId::new(42);
const PAIR: TableId = TableId::new(43);

const PLACE: SchemaAspectId = SchemaAspectId::new(1);
const COST: SchemaAspectId = SchemaAspectId::new(2);
const WEIGHT: SchemaAspectId = SchemaAspectId::new(3);
const STEPS: SchemaAspectId = SchemaAspectId::new(4);
const LEFT: SchemaAspectId = SchemaAspectId::new(5);
const RIGHT: SchemaAspectId = SchemaAspectId::new(6);
const PRICE: SchemaAspectId = SchemaAspectId::new(7);
const JOINED: SchemaAspectId = SchemaAspectId::new(8);

const MADE_BY: u32 = 1;

fn joined() -> PairInputs {
    let end = PairEnd {
        table: PART,
        index: PLACE,
        keys: vec![PLACE],
        status: None,
    };
    PairInputs {
        version: 1,
        row_version: 1,
        pad: None,
        ends: [end.clone(), end],
        sides: [LEFT, RIGHT],
        fields: BTreeSet::from([PLACE]),
        detail: BTreeSet::from([COST]),
        payload: Some(PRICE),
    }
}

fn built(pairs: PairInputs, linked: Option<SchemaAspectId>) -> Result<Schema, Error> {
    let field = |aspect, table, policy| AspectDecl::field(aspect, table, policy);
    let (open, priced) = (FieldPolicy::Open, FieldPolicy::Sensitive);
    let mut join = DerivedDecl::tracked(JOINED, |_, _| Ok(DerivedOutput::Absent))
        .emits(PAIR)
        .pairs(pairs);
    if let Some(field) = linked {
        join = join.linked_input(LinkedInput {
            relation: MADE_BY,
            target: worth_relational::LinkedTarget::Direct,
            field,
        });
    }
    let one = GraphLaw::Cardinality {
        max_out: Some(1),
        max_in: None,
    };
    [PART, RECIPE, PAIR]
        .into_iter()
        .fold(Schema::builder(), |schema, table| schema.table(table))
        .aspect(field(PLACE, PART, open))
        .aspect(field(COST, PART, priced))
        .aspect(field(WEIGHT, RECIPE, open).public_projection(1))
        .aspect(field(STEPS, RECIPE, open))
        .aspect(field(LEFT, PAIR, open))
        .aspect(field(RIGHT, PAIR, open))
        .aspect(field(PRICE, PAIR, priced))
        .aspect(field(JOINED, PART, open))
        .relation(RelationDecl::new(MADE_BY, PART, RECIPE).law(one))
        .index(IndexDecl::Ordered {
            aspect: PLACE,
            field: 0,
        })
        .derived(join)
        .build()
}

#[track_caller]
fn refused(built: Result<Schema, Error>, why: &str) {
    match built {
        Err(Error::Schema(reason)) => assert!(reason.contains(why), "{reason}"),
        other => panic!("expected a refusal naming `{why}`, got {:?}", other.err()),
    }
}

#[test]
fn a_decision_reads_exactly_what_a_stand_in_keeps() {
    let model =
        include_str!("../../../../proofs/lean/composition/witnessed_settlement/SettledPairs.lean");
    let decides = |field| PairInputs {
        fields: BTreeSet::from([field]),
        ..joined()
    };
    let admitted = [
        built(joined(), Some(WEIGHT)),
        built(joined(), Some(STEPS)),
        built(decides(COST), None),
    ];
    let admitted = admitted.map(|schema| u64::from(schema.is_ok()));
    assert_eq!(admitted.as_slice(), lean_vector(model, "releasedVector"));
}

#[test]
fn a_payload_and_its_inputs_share_one_policy() {
    built(joined(), None).unwrap();
    let why = "its payload by one policy";
    let mixed = BTreeSet::from([PLACE, COST]);
    for (detail, payload) in [
        (mixed, Some(PRICE)),
        (BTreeSet::from([COST]), Some(LEFT)),
        (BTreeSet::from([COST]), None),
    ] {
        let pairs = PairInputs {
            detail,
            payload,
            ..joined()
        };
        refused(built(pairs, None), why);
    }
    let [mut left, right] = joined().ends;
    left.keys = vec![COST];
    let ends = [left, right];
    refused(built(PairInputs { ends, ..joined() }, None), why);
}

#[test]
fn both_ends_of_a_join_are_indexed() {
    let [left, mut right] = joined().ends;
    right.index = COST;
    right.keys = vec![];
    let policy = "its payload by one policy";
    let ends = [left.clone(), right.clone()];
    refused(built(PairInputs { ends, ..joined() }, None), policy);
    right.index = JOINED;
    let ends = [left, right];
    refused(
        built(PairInputs { ends, ..joined() }, None),
        "joins two indexes",
    );
}
