//! A consumer supplies an ordinary read-only computation over a typed scope.
use worth_query_decl::facade::{WorthQueryReading, WorthQuerySchema};
use worth_query_host::facade::primary_graph::{
    InspectProjectionReader, WorthQueryInvariantEntityIdentity, WorthQueryReadingMeta,
    WorthQuerySimpleReading,
};

#[derive(WorthQuerySchema)]
#[worth_query(schema, owner = "reference.reading", members(Item, DescribeItemRead))]
struct Schema;

#[derive(WorthQuerySchema)]
#[worth_query(entity, aspects())]
struct Item;

#[derive(WorthQueryReading)]
#[worth_query(schema = Schema, identity = "reference.reading.describe_item", scope = Item, reads(Item))]
struct DescribeItem;

impl WorthQuerySimpleReading<Schema> for DescribeItem {
    type Value = &'static str;

    fn read(
        &self,
        _: &mut InspectProjectionReader<'_, '_, Schema, DescribeItemRead>,
        _: &WorthQueryInvariantEntityIdentity<Schema, Item>,
        _: &(),
    ) -> Result<Self::Value, Self::Stopped> {
        Ok("item")
    }
}

#[test]
fn derived_reading_keeps_explicit_identity_and_default_parameters() {
    fn accepts_reading<R>()
    where
        R: WorthQuerySimpleReading<Schema, Parameters = (), Stopped = core::convert::Infallible>,
    {
        assert_eq!(R::IDENTITY, "reference.reading.describe_item");
        assert_eq!(R::VERSION, 1);
    }

    accepts_reading::<DescribeItem>();
    assert_eq!(<DescribeItem as WorthQueryReadingMeta<Schema>>::VERSION, 1);
    use worth_query_decl::facade::application_schema::ApplicationSchema;
    Schema::declaration().expect("the generated read operation belongs to the declared schema");
}
