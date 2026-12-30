//! A derived output carries only fields its own field policies disclose as
//! narrowly: it may read an aspect, of its own row, its sheet or a sibling
//! cell, by point or by cluster scan, only when the output fed by each of
//! that aspect's fields discloses as the output alone. An open output reads
//! open fields, as does an output of no fields, which still shows whether
//! it was produced; a sensitive one reads open and sensitive fields; none
//! reads a capability's field or a secret. Any other read refuses the
//! commit, whatever the rows hold.

use worth_authz::{Ability, AbilityId, FieldPolicy, RebacPolicy, Rights};
use worth_id::{EntityId, SchemaAspectId};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, DerivedReads, Error, ProducerStop, Schema, MAIN,
};
use worth_store::RamDisk;
use worth_value::Value;

use super::co_disclosure_world::{CELLS, POINTS};
use super::fixture::{clock, open, SCOPE};

/// The output each case produces on a cell.
const OUTPUT: SchemaAspectId = SchemaAspectId::new(80);
/// The first of four input aspects on cells, then four on sheets, one per
/// policy of [`POLICIES`].
const CELL_INPUTS: u32 = 81;
const SHEET_INPUTS: u32 = 85;

/// What the capability field of each cell and sheet needs.
const AUDIT: AbilityId = AbilityId::named("cells", "audit");

fn policies() -> [FieldPolicy; 4] {
    let capability = AUDIT;
    [
        FieldPolicy::Open,
        FieldPolicy::Sensitive,
        FieldPolicy::Capability(capability),
        FieldPolicy::Secret,
    ]
}

/// Where a case's producer reads its input.
#[derive(Clone, Copy, Debug)]
enum Source {
    Own,
    Sheet,
    Sibling,
    Scan,
}

fn read(
    reads: &mut DerivedReads<'_, '_>,
    cell: EntityId,
    source: Source,
    input: u32,
) -> Result<(), ProducerStop> {
    let on_cell = SchemaAspectId::new(CELL_INPUTS + input);
    match source {
        Source::Own => reads.get(cell, on_cell).map(drop),
        Source::Sheet => {
            (reads.get(CELLS.owner_of(1), SchemaAspectId::new(SHEET_INPUTS + input))).map(drop)
        }
        Source::Sibling => match reads.follow(cell, POINTS, 0)? {
            Some(sibling) => reads.get(sibling, on_cell).map(drop),
            None => Ok(()),
        },
        Source::Scan => reads.scan_cluster(1, on_cell, |_, _| {}).map(drop),
    }
}

/// Whether a commit placing a cell whose output, of fields `output`,
/// reads input `input` from `source` is admitted.
fn admitted(output: &'static [FieldPolicy], source: Source, input: u32) -> bool {
    let mut schema = (Schema::builder().table(CELLS.owner).table(CELLS.child))
        .aspect(AspectDecl::fields(OUTPUT, CELLS.child, output))
        .aspect(AspectDecl::fields(
            POINTS,
            CELLS.child,
            &[FieldPolicy::Open],
        ));
    for (at, policy) in (0..).zip(policies()) {
        let on_cell = SchemaAspectId::new(CELL_INPUTS + at);
        let on_sheet = SchemaAspectId::new(SHEET_INPUTS + at);
        schema = (schema.aspect(AspectDecl::fields(on_cell, CELLS.child, &[policy])))
            .aspect(AspectDecl::fields(on_sheet, CELLS.owner, &[policy]));
    }
    let schema = (CELLS.declare(schema))
        .policy(CELLS.inherited(
            RebacPolicy::new().with_abilities(Rights::NONE.with(Ability::Custom(AUDIT))),
        ))
        .derived(DerivedDecl::tracked(OUTPUT, move |reads, cell| {
            read(reads, cell, source, input)?;
            Ok(DerivedOutput::Inline(vec![Value::Int(0); output.len()]))
        }))
        .build()
        .expect("the fields schema is valid");
    let home = open(&RamDisk::new(), schema, &clock());
    let committed = home.act(MAIN, |tx| {
        let sibling = CELLS.create(tx, 1, SCOPE)?;
        let cell = CELLS.create(tx, 1, SCOPE)?;
        tx.put(cell, POINTS, vec![Value::Entity(sibling)])
    });
    match committed {
        Ok(_) => true,
        Err(Error::ProducerDefect { .. }) => false,
        Err(other) => panic!("refused for another reason: {other:?}"),
    }
}

#[test]
fn an_output_reads_only_fields_its_own_policies_disclose_as_narrowly() {
    // Rows: open, sensitive, capability, secret inputs.
    let cases: [(&[FieldPolicy], _); 3] = [
        (&[FieldPolicy::Open], [true, false, false, false]),
        (&[], [true, false, false, false]),
        (&[FieldPolicy::Sensitive], [true, true, false, false]),
    ];
    for (output, readable) in cases {
        for source in [Source::Own, Source::Sheet, Source::Sibling, Source::Scan] {
            for (input, expected) in (0..).zip(readable) {
                assert_eq!(
                    admitted(output, source, input),
                    expected,
                    "a {output:?} output reading input {input} from {source:?}"
                );
            }
        }
    }
}
