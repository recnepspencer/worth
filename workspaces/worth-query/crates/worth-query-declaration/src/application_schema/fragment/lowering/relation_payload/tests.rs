//! Uniqueness is a native entity-field rule and has no relation-field meaning.
use crate::application_schema::{
    ApplicationSchema, ApplicationSchemaDeclaration, ApplicationSchemaDeclarationDenial,
    U64ApplicationValueBinding, ValueDecodeAdmission,
    fragment::{self, Aspect, BindingSet, Entity, Fragment, Record, Relation, Shape, WithAspects},
};

struct Schema<const UNIQUE: bool>;
impl<const UNIQUE: bool> ApplicationSchema for Schema<UNIQUE> {
    const NAME: &'static str = "RelationFieldUniqueness";

    fn declaration() -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
        fragment::declare(Self)
    }
}

impl<const UNIQUE: bool> Fragment for Schema<UNIQUE> {
    type Truth = crate::facade::application_schema::fragment::Branched;
    const NAME: &'static str = <Self as ApplicationSchema>::NAME;
    type Bindings = Columns<UNIQUE>;
    type Members = (Node,);
}

struct Node;
impl Entity for Node {
    type Placement = crate::facade::application_schema::fragment::Inherited;
    const NAME: &'static str = "node";
    type Aspects = ();
    type Relations = (WithAspects<Link, (Payload,)>,);
}

struct Link;
impl Relation for Link {
    const NAME: &'static str = "link";
    type To = Node;
}

struct Payload;
impl Aspect for Payload {
    const NAME: &'static str = "payload";
    type Row = Row;
}

struct Row(u64);
struct Columns<const UNIQUE: bool>;
impl<const UNIQUE: bool> BindingSet for Columns<UNIQUE> {
    type Work<'a> = ValueDecodeAdmission<'a>;

    fn with_admission<T>(
        work: &mut Self::Work<'_>,
        run: impl FnOnce(&mut ValueDecodeAdmission<'_>) -> T,
    ) -> T {
        run(work)
    }
}

impl<const UNIQUE: bool> fragment::Scalar<u64> for Columns<UNIQUE> {
    type Binding = U64ApplicationValueBinding;
}

impl<const UNIQUE: bool> Record<Row> for Columns<UNIQUE> {
    fn record() -> impl Shape<Row, Self> {
        let column = fragment::field("tag", |row: &Row| row.0);
        let column = if UNIQUE { column.unique() } else { column };
        column.build(|tag, _: &mut ValueDecodeAdmission<'_>| {
            Ok::<_, std::convert::Infallible>(Row(tag))
        })
    }
}

#[test]
fn relation_field_uniqueness_is_refused_during_lowering() {
    assert!(Schema::<false>::declaration().is_ok());
    assert!(matches!(
        Schema::<true>::declaration(),
        Err(ApplicationSchemaDeclarationDenial::InvalidRecord { path }) if path.ends_with(".tag"),
    ));
}
