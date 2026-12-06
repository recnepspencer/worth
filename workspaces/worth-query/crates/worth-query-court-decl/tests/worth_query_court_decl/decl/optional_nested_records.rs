use std::convert::Infallible;
use worth_query_testkit_decl::fragment_fixture::*;

#[derive(Debug, Eq, PartialEq)]
struct Child {
    label: Option<u64>,
    required: u64,
}

#[derive(Debug, Eq, PartialEq)]
struct OptionalRow(Option<Child>);

impl Record<Child> for Bindings {
    fn record() -> impl Shape<Child, Self> {
        field("label", |row: &Child| row.label)
            .then(field("required", |row: &Child| row.required))
            .build(
                |Then((label,), (required,)), _: &mut ValueDecodeAdmission<'_>| {
                    Ok::<_, Infallible>(Child { label, required })
                },
            )
    }
}

impl Record<OptionalRow> for Bindings {
    fn record() -> impl Shape<OptionalRow, Self> {
        field("child", |row: &OptionalRow| {
            row.0.as_ref().map(|child| Child {
                label: child.label,
                required: child.required,
            })
        })
        .build(|child, _: &mut ValueDecodeAdmission<'_>| Ok::<_, Infallible>(OptionalRow(child)))
    }
}

#[test]
fn nested_record_presence_round_trips_with_or_without_optional_leaves() {
    let shape = <Bindings as Record<OptionalRow>>::record();
    let mut work = |_, _| Ok(());
    let absent = shape.encode(&OptionalRow(None), "row").unwrap();
    assert!(absent.is_empty());
    assert_eq!(
        shape.decode(&absent, "row", &mut work).unwrap(),
        OptionalRow(None)
    );
    for label in [None, Some(0)] {
        let row = OptionalRow(Some(Child { label, required: 8 }));
        let encoded = shape.encode(&row, "row").unwrap();
        assert_eq!(
            encoded["row.child.__record_presence"],
            ApplicationValue::Bool(true)
        );
        assert_eq!(encoded.len(), 2 + usize::from(label.is_some()));
        assert_eq!(shape.decode(&encoded, "row", &mut work).unwrap(), row);
    }
}

#[test]
fn nested_record_refuses_orphan_fields_missing_required_fields_and_invalid_markers() {
    let shape = <Bindings as Record<OptionalRow>>::record();
    let mut work = |_, _| Ok(());
    let valid = shape
        .encode(
            &OptionalRow(Some(Child {
                label: Some(9),
                required: 8,
            })),
            "row",
        )
        .unwrap();
    let marker = "row.child.__record_presence";
    let required = "row.child.required";

    let mut orphan = valid.clone();
    orphan.remove(marker);
    let refused = shape.decode(&orphan, "row", &mut work).unwrap_err();
    assert_eq!(refused.path(), marker);
    assert!(matches!(refused.kind(), RecordRefusalKind::MissingField));

    let mut partial = valid;
    partial.remove(required);
    let refused = shape.decode(&partial, "row", &mut work).unwrap_err();
    assert_eq!(refused.path(), required);
    assert!(matches!(refused.kind(), RecordRefusalKind::MissingField));

    partial.insert(marker.to_owned(), ApplicationValue::Bool(false));
    let refused = shape.decode(&partial, "row", &mut work).unwrap_err();
    assert_eq!(refused.path(), marker);
    assert!(matches!(
        refused.kind(),
        RecordRefusalKind::InvalidRecordPresence
    ));
}

#[derive(Debug, Eq, PartialEq)]
struct SparseRow(Option<OptionalText>);

impl Record<SparseRow> for Bindings {
    fn record() -> impl Shape<SparseRow, Self> {
        field("child", |row: &SparseRow| row.0.clone())
            .build(|child, _: &mut ValueDecodeAdmission<'_>| Ok::<_, Infallible>(SparseRow(child)))
    }
}

#[test]
fn a_present_record_with_no_scalar_values_is_distinct_from_an_absent_record() {
    let shape = <Bindings as Record<SparseRow>>::record();
    let present = SparseRow(Some(OptionalText { text: None }));
    let encoded = shape.encode(&present, "row").unwrap();
    assert_eq!(encoded.len(), 1);
    assert_eq!(
        encoded["row.child.__record_presence"],
        ApplicationValue::Bool(true)
    );
    let mut work = |_, _| Ok(());
    assert_eq!(shape.decode(&encoded, "row", &mut work).unwrap(), present);
}

struct Model;
impl Fragment for Model {
    type Truth = Branched;
    const NAME: &'static str = "nested_records";
    type Bindings = Bindings;
    type Members = (Sample,);
}
impl ApplicationSchema for Model {
    const OWNER: &'static str = "record-shape-court";
    const NAME: &'static str = <Self as Fragment>::NAME;
    const MAJOR: u32 = 1;
    const MINOR: u32 = 0;
    fn declaration(
    ) -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
        declare(Self)
    }
}

struct Sample;
impl Entity for Sample {
    type Placement = Inherited;
    const NAME: &'static str = "sample";
    type Aspects = (Facts,);
    type Relations = ();
}
struct Facts;
impl Aspect for Facts {
    const NAME: &'static str = "facts";
    type Row = OptionalRow;
}

#[test]
fn lowering_distinguishes_optional_child_presence_from_required_parent_presence() {
    let schema = declare(Model).unwrap();
    let fields: Vec<_> = schema
        .erased()
        .members()
        .iter()
        .filter_map(|member| match member {
            ApplicationSchemaMember::Field {
                field, presence, ..
            } => Some((field.as_str(), *presence)),
            _ => None,
        })
        .collect();
    use ApplicationFieldPresence::{Optional, Required};
    assert_eq!(
        fields,
        [
            ("__record_presence", Required),
            ("child.__record_presence", Optional),
            ("child.label", Optional),
            ("child.required", Optional),
        ]
    );
}

#[test]
fn nested_record_presence_cannot_be_selected_as_an_application_column() {
    let marker = FieldSelection::<Model, Sample, Facts, bool>::at("child.__record_presence");
    assert!(matches!(
        marker.resolve(),
        Err(ApplicationSchemaDeclarationDenial::InvalidRecordField { .. })
    ));
}
