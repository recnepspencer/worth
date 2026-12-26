//! A schema admits a producer's cross-class input, and a gate's followed
//! read, only over what the row's own declaration releases: a public
//! projection, along links the reader or that row holds. A producer reading
//! emitted rows settles after their writers, so such readers never form a
//! cycle.

use worth_authz::{BranchPolicyId, FieldPolicy, GateId};
use worth_id::{SchemaAspectId, TableId};
use worth_relational::{
    AspectDecl, BranchPolicyDecl, DerivedDecl, DerivedOutput, Error, FollowHop, GateDecl,
    InvariantFollow, InvariantScope, LinkedInput, RelationDecl, Schema, SchemaBuilder,
    WalkDirection,
};
use worth_value::GraphLaw;

const PART: TableId = TableId::new(31);
/// Emitted for each part.
const STATE: TableId = TableId::new(32);
const USE: TableId = TableId::new(33);
/// Emitted for each use.
const SHOWN: TableId = TableId::new(34);

const SIZE: SchemaAspectId = SchemaAspectId::new(1);
const COST: SchemaAspectId = SchemaAspectId::new(2);
const VIEW: SchemaAspectId = SchemaAspectId::new(3);
const COUNT: SchemaAspectId = SchemaAspectId::new(4);
const SOLVED: SchemaAspectId = SchemaAspectId::new(5);
const DRAWN: SchemaAspectId = SchemaAspectId::new(6);

const USES: u32 = 1;
const STATE_OF: u32 = 2;
const SHOWN_OF: u32 = 3;
/// A part's own link to one use of it.
const SAMPLE: u32 = 4;
/// A use may name many parts.
const LISTS: u32 = 5;

const TO_SIZE: LinkedInput = LinkedInput {
    relation: USES,
    back: Some(STATE_OF),
    field: SIZE,
};

fn sole(kind: u32, from: TableId, to: TableId, max_in: Option<u64>) -> RelationDecl {
    RelationDecl::new(kind, from, to).law(GraphLaw::Cardinality {
        max_out: Some(1),
        max_in,
    })
}

fn tables() -> SchemaBuilder {
    let open = |aspect, table| AspectDecl::field(aspect, table, FieldPolicy::Open);
    Schema::builder()
        .table(PART)
        .table(STATE)
        .table(USE)
        .table(SHOWN)
        .aspect(open(SIZE, STATE).public_projection(1))
        .aspect(open(COST, STATE))
        .aspect(open(VIEW, SHOWN).public_projection(1))
        .aspect(open(COUNT, USE))
        .aspect(open(SOLVED, PART))
        .aspect(open(DRAWN, USE))
        .relation(sole(USES, USE, PART, None))
        .relation(sole(STATE_OF, STATE, PART, Some(1)))
        .relation(sole(SHOWN_OF, SHOWN, USE, Some(1)))
        .relation(sole(SAMPLE, PART, USE, None))
        .relation(RelationDecl::new(LISTS, USE, PART))
}

fn producer(output: SchemaAspectId, table: TableId, link: u32) -> DerivedDecl {
    DerivedDecl::tracked(output, |_, _| Ok(DerivedOutput::Absent))
        .emits(table)
        .emits_link(link)
}

/// Parts solved into states, and uses drawn from `input`.
fn reading(input: LinkedInput) -> SchemaBuilder {
    tables()
        .derived(producer(SOLVED, STATE, STATE_OF))
        .derived(producer(DRAWN, SHOWN, SHOWN_OF).linked_input(input))
}

#[track_caller]
fn refused(built: Result<Schema, Error>, why: &str) {
    match built {
        Err(Error::Schema(reason)) => assert!(reason.contains(why), "{reason}"),
        other => panic!("expected a refusal naming `{why}`, got {:?}", other.err()),
    }
}

#[test]
fn a_linked_input_is_a_public_projection_along_sole_links() {
    reading(TO_SIZE).build().unwrap();
    let field = |field| LinkedInput { field, ..TO_SIZE };
    let input = |relation, back, field| LinkedInput {
        relation,
        back,
        field,
    };
    let projection = "must be a public projection";
    let links = "follows single, directed links";
    for (input, why) in [
        (field(COST), projection),
        // A producer's own output is read only by its audience.
        (input(USES, None, SOLVED), projection),
        (field(VIEW), links),
        (input(LISTS, Some(STATE_OF), SIZE), links),
        // Many uses name one part.
        (input(USES, Some(USES), COUNT), links),
        (input(SAMPLE, None, COUNT), links),
    ] {
        refused(reading(input).build(), why);
    }
}

#[test]
fn readers_of_emitted_rows_form_no_cycle_and_keep_no_stage() {
    let back = LinkedInput {
        relation: SAMPLE,
        back: Some(SHOWN_OF),
        field: VIEW,
    };
    let cycle = tables()
        .derived(producer(SOLVED, STATE, STATE_OF).linked_input(back))
        .derived(producer(DRAWN, SHOWN, SHOWN_OF).linked_input(TO_SIZE));
    assert!(matches!(cycle.build(), Err(Error::ProducerStageCycle)));
    let terminal = producer(DRAWN, SHOWN, SHOWN_OF)
        .linked_input(TO_SIZE)
        .terminal_rows(1);
    refused(
        tables()
            .derived(producer(SOLVED, STATE, STATE_OF))
            .derived(terminal)
            .build(),
        "neither ranked nor terminal",
    );
}

/// A gate over uses following `hops` to rows it reads `reads` of.
fn gated(
    hops: &[(u32, WalkDirection, TableId)],
    reads: &[SchemaAspectId],
) -> Result<Schema, Error> {
    let hops = (hops.iter())
        .map(|&(relation, direction, table)| FollowHop {
            relation,
            direction,
            table,
        })
        .collect();
    let gate = GateDecl::new(
        (GateId::new(1), USE),
        &[COUNT],
        |_| Ok(InvariantScope::Changed),
        |_, _, _, _| Ok(()),
    )
    .follows(InvariantFollow {
        hops,
        reads: reads.to_vec(),
    });
    tables()
        .branch_policy(BranchPolicyDecl::new(BranchPolicyId::new(1)).gate(gate))
        .build()
}

#[test]
fn a_gate_follows_only_released_links_to_public_projections() {
    let state = [
        (USES, WalkDirection::Out, PART),
        (STATE_OF, WalkDirection::In, STATE),
    ];
    gated(&state, &[SIZE]).unwrap();
    // A gate judges every row it reaches, so its links need not be sole.
    let listed = [(LISTS, WalkDirection::Out, PART), state[1]];
    gated(&listed, &[SIZE]).unwrap();
    for reads in [&[COST][..], &[SIZE, COST], &[]] {
        refused(gated(&state, reads), "only public projections");
    }
    // The part between two uses holds the second link.
    let through = [
        state[0],
        (SAMPLE, WalkDirection::Out, USE),
        (SHOWN_OF, WalkDirection::In, SHOWN),
    ];
    refused(
        gated(&through, &[VIEW]),
        "its own row or the projected row holds",
    );
}

#[test]
fn only_a_released_field_can_feed_a_witnessed_path() {
    let paths = include_str!(
        "../../../../proofs/lean/composition/witnessed_settlement/WitnessRelease.lean"
    );
    let expected = super::stored_value_conformance::lean_vector(paths, "projectionVector");
    let admission = [SIZE, COST].map(|field| {
        let input = LinkedInput {
            relation: 6,
            back: None,
            field,
        };
        let producer = DerivedDecl::tracked(DRAWN, |_, _| Ok(DerivedOutput::Absent))
            .emits(TableId::new(35))
            .witnessed_rows();
        u64::from(
            tables()
                .table(TableId::new(35))
                .relation(sole(6, USE, STATE, None))
                .derived(producer.linked_input(input))
                .build()
                .is_ok(),
        )
    });
    assert_eq!(admission.as_slice(), expected);
}

#[test]
fn a_witnessed_producer_cannot_emit_its_own_subject_table() {
    let writer = DerivedDecl::tracked(SOLVED, |_, _| Ok(DerivedOutput::Absent))
        .emits(PART)
        .witnessed_rows();
    refused(
        Schema::builder()
            .table(PART)
            .aspect(AspectDecl::field(SOLVED, PART, FieldPolicy::Open))
            .derived(writer)
            .build(),
        "producer subject cycle",
    );
}
