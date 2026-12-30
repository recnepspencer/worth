//! The lawful door beside the fences on recorded readings.

#[test]
fn a_tracked_reading_can_be_owned_with_its_unique_lease() {
    use worth_relational::{ReadSession, ReadingLease, RecordedRead, RecordedReads};
    fn take(lease: ReadingLease, reads: RecordedReads) -> (ReadingLease, RecordedReads) {
        (lease, reads)
    }
    let _ = take;
    let mut session = ReadSession::default();
    session.observe(RecordedRead::Relation { relation: 7 });
    assert_eq!(session.finish().units(), 1);
}

#[test]
fn memo_declarations_and_projections_can_name_the_row_read() {
    use worth_query_decl::{
        Declares, Entity, EntityRef, WorthProducer, WorthProjection, WorthSchema,
    };
    use worth_query_host::{Confined, Error};

    #[derive(WorthSchema)]
    #[worth(entity = "stock.item")]
    pub struct Item {
        pub sku: u64,
    }

    #[derive(WorthProjection)]
    #[worth(of = Item)]
    pub struct Code {
        pub sku: u64,
    }

    #[derive(WorthProducer)]
    #[worth(producer = "stock.codes", evaluation = fresh, question = EntityRef<Item>, output = u64, memo(Item::SKU), reads(Item::SKU))]
    pub struct Codes;

    fn project<P: Declares<Entity, Item>, W>(
        r: &Confined<'_, P, W>,
        item: EntityRef<Item>,
    ) -> Result<u64, Error> {
        Ok(r.project::<Code>(item)?.sku)
    }
    let _ = project::<Control, Codes>;
    worth_query_decl::worth_program! {
        pub struct Control;
        name: "stock", entities: [Item], producers: [Codes],
        authorization: worth_query_decl::BranchAuthorization::all_from(worth_query_decl::RebacPolicy::new()),
    }
    assert_eq!(
        Codes::PRODUCER.memo_footprint().unwrap().fields(),
        &[Item::SKU.id()]
    );
}
