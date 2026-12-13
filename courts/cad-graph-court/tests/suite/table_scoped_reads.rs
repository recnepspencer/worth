//! A selection, and an index probe that cannot narrow, read only the rows
//! of their aspect's own table. After a cold reopen, what they load
//! follows that table's rows: sixteen times as many rows of another table
//! beside them, in the very same cluster, leave it all but unchanged.

use worth_authz::FieldPolicy;
use worth_home::Home;
use worth_id::{SchemaAspectId, TableId};
use worth_relational::{AspectDecl, IndexDecl, ReadView, Schema, Select, MAIN};
use worth_store::{RamDisk, RamMedia};
use worth_value::Value;

use cad_graph_court::{clock, config, reader, READER, SCOPE};

const DOC: TableId = TableId::new(70);
const BULK: TableId = TableId::new(71);
/// An open tag and a sensitive one, multikey-indexed: a probe cannot
/// narrow to the index's candidates and reads every row of the aspect.
const GUARDED: SchemaAspectId = SchemaAspectId::new(70);
/// One open text field of the unrelated table.
const FILLER: SchemaAspectId = SchemaAspectId::new(71);
/// The cluster both tables' rows share.
const CLUSTER: u64 = 1;
const DOCS: usize = 16;

fn schema() -> Schema {
    Schema::builder()
        .table(DOC)
        .table(BULK)
        .aspect(AspectDecl::fields(
            GUARDED,
            DOC,
            &[FieldPolicy::Open, FieldPolicy::Sensitive],
        ))
        .aspect(AspectDecl::fields(FILLER, BULK, &[FieldPolicy::Open]))
        .index(IndexDecl::Multikey { aspect: GUARDED })
        .build()
        .expect("the schema is valid")
}

fn open(disk: &RamDisk) -> Home {
    Home::open(RamMedia::new(disk), schema(), config(&clock()))
        .expect("the home opens")
        .0
}

fn text(value: &str) -> Value {
    Value::text(value.to_owned())
}

/// A checkpointed home holding a few documents and `unrelated` rows of
/// another table in the documents' own cluster.
fn checkpointed(unrelated: usize) -> RamDisk {
    let disk = RamDisk::new();
    let home = open(&disk);
    home.act(MAIN, |tx| {
        reader(tx)?;
        for at in 0..DOCS {
            let doc = tx.create(DOC, CLUSTER, SCOPE)?;
            tx.put(
                doc,
                GUARDED,
                vec![text("tag"), Value::Int(i64::try_from(at).unwrap())],
            )?;
        }
        for at in 0..unrelated {
            let row = tx.create(BULK, CLUSTER, SCOPE)?;
            tx.put(row, FILLER, vec![text(&format!("unrelated row {at}"))])?;
        }
        Ok(())
    })
    .unwrap();
    home.checkpoint().unwrap();
    disk
}

/// The tree nodes `read` loads from a cold reopen of `disk`.
fn cold_loads(disk: &RamDisk, read: impl Fn(&ReadView)) -> u64 {
    let home = open(disk);
    let view = home.view(MAIN, READER, None).unwrap();
    let before = home.tree_loads().unwrap();
    read(&view);
    home.tree_loads().unwrap() - before
}

/// What a select, a select in the documents' cluster and a probe that
/// cannot narrow each load cold, beside `unrelated` rows of another table.
fn document_reads(unrelated: usize) -> [u64; 3] {
    let disk = checkpointed(unrelated);
    let every = cold_loads(&disk, |view| {
        let page = view.select(&Select::new(GUARDED)).unwrap();
        assert_eq!(page.rows().len(), DOCS);
    });
    let in_cluster = cold_loads(&disk, |view| {
        let select = Select::new(GUARDED).in_cluster(CLUSTER);
        assert_eq!(view.select(&select).unwrap().rows().len(), DOCS);
    });
    let probed = cold_loads(&disk, |view| {
        assert_eq!(view.probe_exact(GUARDED, &text("tag")).unwrap().len(), DOCS);
    });
    [every, in_cluster, probed]
}

#[test]
fn reads_of_one_aspect_load_its_table_never_another_tables_rows() {
    let small = document_reads(1_000);
    let large = document_reads(16_000);
    println!("cold loads beside 1,000 unrelated rows {small:?}, beside 16,000 {large:?}");
    let reads = ["select", "cluster select", "probe"];
    for ((read, small), large) in reads.into_iter().zip(small).zip(large) {
        // A deeper tree costs a few more loads per lookup; scanning the
        // other table's rows costs sixteen times as many.
        assert!(
            large * 2 < small * 3,
            "a {read} of {DOCS} documents loaded {small} nodes beside 1,000 unrelated rows \
             and {large} beside 16,000: it read the other table's rows"
        );
    }
}
