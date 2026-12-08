//! A schema admits exactly the rows it declares.
use worth_value::{Error, FieldDescriptor, SchemaDescriptor, Value, ValueKind};

fn invoice() -> SchemaDescriptor {
    SchemaDescriptor::new(
        "acme.invoice",
        1,
        vec![
            FieldDescriptor::required("number", ValueKind::UInt),
            FieldDescriptor::optional("memo", ValueKind::Text),
        ],
    )
    .unwrap()
}

#[test]
fn rows_with_declared_kinds_and_required_fields_are_admitted() {
    let schema = invoice();
    assert_eq!(schema.admit(&[Some(Value::UInt(7)), None]), Ok(()));
    assert_eq!(
        schema.admit(&[Some(Value::UInt(7)), Some(Value::Text("paid".into()))]),
        Ok(())
    );
    assert_eq!(schema.field("memo").map(|(at, _)| at), Some(1));
}

#[test]
fn rows_that_differ_from_the_declaration_are_refused_by_field() {
    let schema = invoice();
    let refused = |row: &[Option<Value>]| match schema.admit(row) {
        Err(Error::SchemaMismatch { field, .. }) => field,
        other => panic!("expected a refusal, got {other:?}"),
    };
    assert_eq!(refused(&[None, None]), "number");
    assert_eq!(refused(&[Some(Value::Int(7)), None]), "number");
    assert_eq!(refused(&[Some(Value::UInt(7))]), "acme.invoice");
    assert!(SchemaDescriptor::new(
        "dup",
        1,
        vec![
            FieldDescriptor::required("a", ValueKind::Bool),
            FieldDescriptor::optional("a", ValueKind::Int),
        ]
    )
    .is_err());
}

#[test]
fn a_schema_round_trips_through_its_column_bytes() {
    let schema = invoice();
    let bytes = worth_value::encode_column(&schema).unwrap();
    assert_eq!(bytes.decode().unwrap(), schema);
}
