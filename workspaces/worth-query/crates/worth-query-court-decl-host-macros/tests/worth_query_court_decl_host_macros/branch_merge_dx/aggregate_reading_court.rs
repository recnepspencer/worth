//! A movement census retains exactly the selected item's contributions.
use worth_query_decl::facade::WorthQueryReading;
use worth_query_host::facade::{
    application_contribution::{
        WorthQueryManagedComputationCheckpoint as Checkpoint, WorthQueryManagedComputationDenial,
    },
    primary_graph::{
        InspectProjectionReader, WorthQueryInvariantEntityIdentity as Identity,
        WorthQueryReading as Reading,
    },
};

use super::*;

#[derive(WorthQueryReading)]
#[worth_query(
    schema = StockSchema, identity = "branch-merge.item-movement-census.v1", scope = Item,
    root = ItemRow::COL.sku, context = Desktop, stopped = String,
    reads(entities(Item, Movement), relations(Moves)), memoize(capacity = 8)
)]
pub struct ItemMovementCensus;

impl Reading<StockSchema> for ItemMovementCensus {
    type Observation = (i64, u64);
    type Value = Self::Observation;

    fn observe(
        &self,
        reader: &mut InspectProjectionReader<'_, '_, StockSchema, ItemMovementCensusRead>,
        item: &Identity<StockSchema, Item>,
        (): &(),
    ) -> Result<Self::Observation, String> {
        let census = reader
            .summarize_exclusive_incoming(Moves::reference(), MovementFacts::quantity(), item)
            .map_err(|cause| format!("{cause:?}"))?;
        Ok((*census.value(), census.source_count()))
    }

    fn compute(
        &self,
        census: Self::Observation,
        _: &mut Checkpoint<'_>,
    ) -> Result<Self::Value, WorthQueryManagedComputationDenial<String>> {
        Ok(census)
    }
}

fn assert_census(session: &Session<'_>, expected: (i64, u64), computes: u64) {
    let (value, ledger) = session
        .with_work_ledger()
        .read::<ItemMovementCensus>(&"bolt".to_owned(), &())
        .unwrap();
    assert_eq!(*value, expected);
    assert_eq!(ledger.reading_computes::<ItemMovementCensus>(), computes);
    assert_eq!(
        ledger.reading_cache_hits::<ItemMovementCensus>(),
        1 - computes
    );
}

#[test]
fn aggregate_reading_keeps_its_answer_until_its_own_contributions_change() {
    on_each_medium("movement-census", |room| {
        let main = room.main();
        let session = room.session();
        assert_census(&session, (0, 0), 1);
        assert_census(&session, (0, 0), 0);

        let receipt = |sku: &str, by: u64, quantity: i64| {
            room.edit_with_key(main, sku, Edit::Move(quantity), by);
        };
        receipt("bolt", 1001, 5);
        assert_census(&session, (5, 1), 1);
        assert_census(&session, (5, 1), 0);
        receipt("nut", 1002, 13);
        let nut = "nut-1002".to_owned();
        room.edit(main, "nut", Edit::UpdateMovement(nut, 14));
        assert_census(&session, (5, 1), 0);

        receipt("bolt", 1003, 7);
        assert_census(&session, (12, 2), 1);
        let first = "bolt-1001".to_owned();
        room.edit(main, "bolt", Edit::UpdateMovement(first.clone(), 8));
        assert_census(&session, (15, 2), 1);
        room.edit(main, "bolt", Edit::UnlinkMovement(first.clone()));
        assert_census(&session, (7, 1), 1);
        room.edit(main, "bolt", Edit::RelinkMovement(first));
        assert_census(&session, (15, 2), 1);
        room.edit(main, "bolt", Edit::DeleteMovement("bolt-1003".to_owned()));
        assert_census(&session, (8, 1), 1);
        assert_census(&session, (8, 1), 0);
        drop(session);

        if room.path.is_some() {
            let reopened = room.reopened();
            let session = reopened.session();
            assert_census(&session, (8, 1), 1);
            assert_census(&session, (8, 1), 0);
            reopened.edit(reopened.main(), "nut", Edit::Move(3));
            assert_census(&session, (8, 1), 0);
            reopened.edit(
                reopened.main(),
                "bolt",
                Edit::UpdateMovement("bolt-1001".to_owned(), 11),
            );
            assert_census(&session, (11, 1), 1);
        }
    });
}
