//! Reopening cannot reuse an output under a different projection contract.
use super::fixture::{clock, config, LABEL, LENGTH, NODE};
use worth_authz::FieldPolicy;
use worth_home::Home;
use worth_relational::{AspectDecl, DerivedDecl, DerivedOutput, Error, RelationDecl, Schema};
use worth_store::{RamDisk, RamMedia};
use worth_value::GraphLaw;

fn schema(identity: Option<u64>) -> Schema {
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
        let value = reads.linked_field(20, LABEL)?;
        Ok(value.map_or(DerivedOutput::Absent, |v| DerivedOutput::Inline(vec![v])))
    })
    .linked_input(20, LABEL);
    Schema::builder()
        .table(NODE)
        .aspect(field)
        .aspect(AspectDecl::field(LENGTH, NODE, FieldPolicy::Open))
        .relation(link)
        .derived(producer)
        .build()
        .unwrap()
}

#[test]
fn wal_and_checkpoint_refuse_a_removed_or_retyped_projection() {
    for checkpoint in [false, true] {
        let disk = RamDisk::new();
        let clock = clock();
        let open = |id| Home::open(RamMedia::new(&disk), schema(id), config(&clock));
        let (home, _) = open(Some(1)).unwrap();
        if checkpoint {
            home.checkpoint().unwrap();
        }
        drop(home);
        disk.crash();
        for missing in [None, Some(2)] {
            assert!(matches!(open(missing), Err(Error::Schema(_))));
        }
        open(Some(1)).unwrap();
    }
}
