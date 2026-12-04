//! Memoized subartifacts belong to the World occurrence that read them.
use worth_query_decl::facade::WorthQueryReading;
use worth_query_host::facade::{
    application_contribution::{
        WorthQueryManagedComputationCheckpoint as Checkpoint, WorthQueryManagedComputationDenial,
    },
    branches::CherryPickParent,
    forks::ForkSpec,
    primary_graph::{
        InspectProjectionReader, WorthQueryInvariantEntityIdentity as Identity,
        WorthQueryReading as Reading,
    },
};

use super::*;

#[derive(WorthQueryReading)]
#[worth_query(
    schema = StockSchema, identity = "branch-merge.item-title.v1", scope = Item,
    root = ItemRow::COL.sku, context = Desktop, stopped = String,
    reads(entities(Item)), memoize(capacity = 16, bytes = 65_536)
)]
pub struct ItemTitle;

impl Reading<StockSchema> for ItemTitle {
    type Observation = String;
    type Value = String;

    fn observe(
        &self,
        reader: &mut InspectProjectionReader<'_, '_, StockSchema, ItemTitleRead>,
        item: &Identity<StockSchema, Item>,
        (): &(),
    ) -> Result<String, String> {
        reader
            .field(item, ItemRow::COL.title)
            .ok_or_else(|| "an item has a title".to_owned())
    }

    fn compute(
        &self,
        title: String,
        _: &mut Checkpoint<'_>,
    ) -> Result<String, WorthQueryManagedComputationDenial<String>> {
        Ok(title)
    }
}

fn check_reading(session: &Session<'_>, title: &str, computations: u64) {
    let (value, ledger) = session
        .with_work_ledger()
        .read::<ItemTitle>(&"bolt".to_owned(), &())
        .unwrap();
    assert_eq!(value.as_str(), title);
    assert_eq!(ledger.reading_computes::<ItemTitle>(), computations);
    assert_eq!(ledger.reading_cache_hits::<ItemTitle>(), 1 - computations);
}

#[test]
fn memoized_readings_stay_with_their_occurrence_across_fork_merge_and_revert() {
    on_each_medium("occurrence-reading", |room| {
        let main = room.main();
        let serving = room.session();
        check_reading(&serving, "bolt", 1);
        check_reading(&serving, "bolt", 0);

        let fork = serving
            .branches()
            .fork_environment(ForkSpec::sandbox("memo-fork"))
            .unwrap();
        let principal = serving.current_principal();
        let scope = serving.fresh_scope();
        let isolated = fork.session(&principal, &scope).unwrap();
        check_reading(&isolated, "bolt", 1);
        check_reading(&isolated, "bolt", 0);

        let side = room.cut(main, "side");
        let draft = room.session().on_branch(side);
        check_reading(&draft, "bolt", 1);
        room.edit(side, "bolt", Edit::Retitle("hex bolt".to_owned()));
        check_reading(&draft, "hex bolt", 1);
        check_reading(&serving, "bolt", 0);

        room.merged(main, side);
        check_reading(&serving, "hex bolt", 1);
        check_reading(&draft, "hex bolt", 0);
        check_reading(&isolated, "bolt", 0);

        let branches = serving.branches();
        let made = RefSpec::History(branches.disclose_head(main).unwrap());
        room.cut(main, "retain-merge");
        let at = room.revision(main);
        branches
            .revert_commit(main, at, &made, CherryPickParent::Mainline(0))
            .unwrap();
        check_reading(&serving, "bolt", 1);
        check_reading(&draft, "hex bolt", 0);
        check_reading(&isolated, "bolt", 0);
    });
}
