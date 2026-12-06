use std::any::TypeId;
use std::convert::Infallible;
use worth_query_testkit_decl::fragment_fixture::*;

struct Model;
impl Fragment for Model {
    type Truth = Branched;
    const NAME: &'static str = "typed_columns";
    type Bindings = ColumnBindings;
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
    type Row = Row;
}

struct Row {
    identity: u64,
    state: u64,
}
struct ColumnBindings;
impl BindingSet for ColumnBindings {
    type Work<'a> = ValueDecodeAdmission<'a>;

    fn with_admission<T>(
        work: &mut Self::Work<'_>,
        decode: impl FnOnce(&mut ValueDecodeAdmission<'_>) -> T,
    ) -> T {
        decode(work)
    }
}
impl Scalar<u64> for ColumnBindings {
    type Binding = U64ApplicationValueBinding;
    const WRITABLE: bool = false;
}

impl Record<Row> for ColumnBindings {
    fn record() -> impl Shape<Row, Self> {
        field("identity", |row: &Row| row.identity)
            .posture(ColumnPosture::Key)
            .and("state", |row: &Row| row.state)
            .posture(ColumnPosture::Writable)
            .build(|identity, state, _: &mut ValueDecodeAdmission<'_>| {
                Ok::<_, Infallible>(Row { identity, state })
            })
    }
}

struct Identity;
impl ColumnKey for Identity {
    type Fragment = Model;
    type Entity = Sample;
    type Aspect = Facts;
    type Value = u64;
    const PATH: &'static str = "identity";
}

struct State;
impl ColumnKey for State {
    type Fragment = Model;
    type Entity = Sample;
    type Aspect = Facts;
    type Value = u64;
    const PATH: &'static str = "state";
}

#[test]
fn same_codec_columns_have_distinct_zero_sized_selectors_and_independent_posture() {
    let identity = Column::<Identity>::new();
    let state = Column::<State>::new();
    assert_ne!(
        TypeId::of::<Column<Identity>>(),
        TypeId::of::<Column<State>>()
    );
    assert_eq!(std::mem::size_of_val(&identity), 0);
    assert_eq!(std::mem::size_of_val(&state), 0);
    let schema = declare(Model).unwrap();
    let fields: Vec<_> = schema
        .erased()
        .members()
        .iter()
        .filter_map(|member| match member {
            ApplicationSchemaMember::Field {
                field, writable, ..
            } => Some((field.as_str(), *writable)),
            _ => None,
        })
        .collect();
    assert_eq!(
        fields,
        [
            (identity.checked().unwrap().locus().field(), false),
            (state.checked().unwrap().locus().field(), true)
        ]
    );
}
