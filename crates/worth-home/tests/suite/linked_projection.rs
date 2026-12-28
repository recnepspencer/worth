//! Reopening cannot reuse an output under a different projection contract,
//! and no contract at all is refused as the schema is built.
use super::fixture::{clock, config, LABEL, LENGTH, NODE};
use worth_authz::FieldPolicy;
use worth_home::Home;
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, Error, LinkedInput, RelationDecl, Schema,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::GraphLaw;

const INPUT: LinkedInput = LinkedInput {
    relation: 20,
    target: worth_relational::LinkedTarget::Direct,
    field: LABEL,
};

fn schema(identity: Option<u64>) -> Result<Schema, Error> {
    let field = AspectDecl::field(LABEL, NODE, FieldPolicy::Open);
    let field = match identity {
        Some(tag) => field.public_projection(tag),
        None => field,
    };
    let link = RelationDecl::new(20, NODE, NODE).law(GraphLaw::Cardinality {
        max_out: Some(1),
        max_in: None,
    });
    let producer = DerivedDecl::tracked(LENGTH, |reads, _| {
        let value = reads.linked_field(INPUT, None)?;
        Ok(value.map_or(DerivedOutput::Absent, |v| DerivedOutput::Inline(vec![v])))
    })
    .linked_input(INPUT);
    Schema::builder()
        .table(NODE)
        .aspect(field)
        .aspect(AspectDecl::field(LENGTH, NODE, FieldPolicy::Open))
        .relation(link)
        .derived(producer)
        .build()
}

#[test]
fn a_schema_refuses_a_linked_input_its_owner_never_released() {
    assert!(matches!(schema(None), Err(Error::Schema(_))));
    schema(Some(1)).unwrap();
}

#[test]
fn wal_and_checkpoint_refuse_a_retyped_projection() {
    for checkpoint in [false, true] {
        let disk = RamDisk::new();
        let clock = clock();
        let open = |id| {
            Home::open(
                RamMedia::new(&disk),
                schema(Some(id)).unwrap(),
                config(&clock),
            )
        };
        let (home, _) = open(1).unwrap();
        if checkpoint {
            home.checkpoint().unwrap();
        }
        drop(home);
        disk.crash();
        assert!(matches!(open(2), Err(Error::Schema(_))));
        open(1).unwrap();
    }
}
