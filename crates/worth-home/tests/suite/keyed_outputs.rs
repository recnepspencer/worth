//! Exclusive writers, branch placement and declaration identity.

mod archive;
mod authority;
mod images;
mod name_readers;
mod placement;
mod split_authority;
mod visibility;

use worth_authz::{Ability, FieldPolicy};
use worth_home::Home;
use worth_id::{SchemaAspectId, ScopeKey, TableId};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, Error, RelationDecl, Schema, SchemaBuilder, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::{GraphLaw, InlineBytes, Value};

use super::fixture::{admit, clock, config, open, principal, SCOPE};

const ORDER: TableId = TableId::new(31);
const LINE: TableId = TableId::new(32);
const RECEIPT: TableId = TableId::new(33);
const OUTPUT: SchemaAspectId = SchemaAspectId::new(1);
const FIELD: SchemaAspectId = SchemaAspectId::new(2);
const SECOND: SchemaAspectId = SchemaAspectId::new(3);

fn writer(aspect: SchemaAspectId, table: TableId) -> DerivedDecl {
    DerivedDecl::tracked(aspect, |reads, _| {
        reads.emit(
            LINE,
            InlineBytes::default(),
            vec![(FIELD, vec![Value::UInt(8)])],
        )?;
        Ok(DerivedOutput::Inline(vec![Value::UInt(1)]))
    })
    .emits(table)
}

fn builder() -> SchemaBuilder {
    Schema::builder()
        .table(ORDER)
        .table(LINE)
        .table(RECEIPT)
        .aspect(AspectDecl::field(OUTPUT, ORDER, FieldPolicy::Open))
        .aspect(AspectDecl::field(FIELD, LINE, FieldPolicy::Open))
        .aspect(AspectDecl::field(SECOND, ORDER, FieldPolicy::Open))
}

#[test]
fn a_second_writer_or_an_owning_edge_cannot_take_a_table() {
    let base = || builder().derived(writer(OUTPUT, LINE));
    assert!(matches!(
        base().derived(writer(SECOND, LINE)).build(),
        Err(Error::Schema("two writers emit the same table"))
    ));
    let owns = RelationDecl::new(1, ORDER, LINE).law(GraphLaw::Owned);
    assert!(matches!(
        base().relation(owns).build(),
        Err(Error::Schema(
            "emitted rows require exclusive producer ownership"
        ))
    ));
    let endpoints = SchemaAspectId::new(4);
    assert!(matches!(
        base()
            .aspect(AspectDecl::fields(endpoints, LINE, &[FieldPolicy::Open; 2]))
            .relation(RelationDecl::new(2, ORDER, RECEIPT).identified_by(endpoints))
            .build(),
        Err(Error::Schema(
            "emitted rows require exclusive producer ownership"
        ))
    ));
    assert!(matches!(
        builder().derived(writer(OUTPUT, ORDER)).build(),
        Err(Error::ProducerOrder {
            problem: worth_relational::OrderProblem::Cycle,
            ..
        })
    ));
}

#[test]
fn only_the_writer_can_create_mutate_move_or_delete_a_line() {
    let home = open(
        &RamDisk::new(),
        builder().derived(writer(OUTPUT, LINE)).build().unwrap(),
        &clock(),
    );
    let reader = principal(1);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let elsewhere = ScopeKey::__from_raw_storage(19);
    let order = home.act(MAIN, |tx| tx.create(ORDER, 21, SCOPE)).unwrap().0;
    let view = home.view(MAIN, reader, None).unwrap();
    let ids = view.entities(LINE, None).unwrap();
    assert_eq!(ids.len(), 1);
    let line = ids[0];
    home.act(MAIN, |tx| {
        assert_eq!(tx.scope_of(line)?, Some(SCOPE));
        let denied = Error::Schema("only the producer may write an emitted row");
        assert_eq!(tx.create(LINE, 21, SCOPE), Err(denied.clone()));
        assert_eq!(
            tx.put(line, FIELD, vec![Value::UInt(2)]),
            Err(denied.clone())
        );
        assert_eq!(tx.remove(line, FIELD), Err(denied.clone()));
        assert_eq!(tx.move_scope(line, elsewhere), Err(denied.clone()));
        assert_eq!(tx.delete(line), Err(denied));
        tx.move_scope(order, elsewhere)
    })
    .unwrap();
    assert!(home
        .view(MAIN, reader, None)
        .unwrap()
        .entities(LINE, None)
        .unwrap()
        .is_empty());
    home.act(MAIN, |tx| {
        assert_eq!(tx.scope_of(line)?, Some(elsewhere));
        assert_eq!(tx.get(line, FIELD)?, Some(vec![Value::UInt(8)]));
        Ok(())
    })
    .unwrap();
}

#[test]
fn changing_the_emitted_table_refuses_reopen() {
    let disk = RamDisk::new();
    let clock = clock();
    let schema = |target| builder().derived(writer(OUTPUT, target)).build().unwrap();
    let home = open(&disk, schema(LINE), &clock);
    home.act(MAIN, |tx| tx.create(ORDER, 4, SCOPE)).unwrap();
    home.checkpoint().unwrap();
    drop(home);
    let reopened = Home::open(RamMedia::new(&disk), schema(RECEIPT), config(&clock));
    assert!(matches!(
        reopened,
        Err(Error::Schema("incompatible index or derived declarations"))
    ));
    drop(open(&disk, schema(LINE), &clock));
}

#[test]
fn a_pending_edge_cannot_sneak_an_emitted_row_into_an_action_cascade() {
    let schema = builder()
        .derived(writer(OUTPUT, LINE))
        .relation(RelationDecl::new(1, ORDER, RECEIPT).law(GraphLaw::Owned))
        .build()
        .unwrap();
    let home = open(&RamDisk::new(), schema, &clock());
    let reader = principal(1);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let order = home.act(MAIN, |tx| tx.create(ORDER, 21, SCOPE)).unwrap().0;
    let view = home.view(MAIN, reader, None).unwrap();
    let line = view.entities(LINE, None).unwrap()[0];
    // The draft can still contain a mistyped edge before seal checks its endpoints.
    let result = home.act(MAIN, |tx| {
        tx.relate(1, order, line)?;
        tx.delete(order)
    });
    assert!(matches!(
        result,
        Err(Error::Schema("only the producer may write an emitted row"))
    ));
    let now = home.view(MAIN, reader, None).unwrap();
    assert_eq!(now.entities(ORDER, None).unwrap(), [order]);
    assert_eq!(now.entities(LINE, None).unwrap(), [line]);
}
