//! Compare the adapter's actual subtree regions across warm edits and cold rebuild.
use super::{
    create_task, delete_task, install, keys,
    queries::FindTitlePrefix,
    rename_task,
    schema::{DaymarkSchema, TitlePrefixIndex},
    title_prefix::TitlePrefixDenial,
};
use std::cell::RefCell;
use worth_query_host::facade::{
    application_entry::WorthQueryApplicationRequestExt,
    ordered_index::{WorthQueryOrderedIndexSources, WorthQueryOrderedSlotBounds},
    primary_graph::WorthQueryManagedIndexProviderStop,
};
use worth_query_testkit_document_retention::facade::document_retention_model::operator_identity::{
    authenticate_operator, request_scope,
};

type Coordinate = (u32, u64, u32);
type Region = (Coordinate, Coordinate);

thread_local! {
    static REGIONS: RefCell<Option<Vec<Region>>> = const { RefCell::new(None) };
}

struct Capture;
impl Drop for Capture {
    fn drop(&mut self) {
        REGIONS.with(|regions| regions.borrow_mut().take());
    }
}

pub(super) fn record(
    summary: &WorthQueryOrderedSlotBounds,
    sources: &WorthQueryOrderedIndexSources<'_, '_, DaymarkSchema, TitlePrefixIndex>,
) -> Result<(), WorthQueryManagedIndexProviderStop<TitlePrefixDenial>> {
    REGIONS.with(|regions| {
        if let Some(regions) = regions.borrow_mut().as_mut() {
            let lower = sources.get(summary.lower())?.entity_id();
            let upper = sources.get(summary.upper())?.entity_id();
            regions.push((
                (
                    lower.partition_value(),
                    lower.local_slot_value(),
                    lower.generation_value(),
                ),
                (
                    upper.partition_value(),
                    upper.local_slot_value(),
                    upper.generation_value(),
                ),
            ));
        }
        Ok(())
    })
}

fn capture(query: impl FnOnce()) -> Vec<Region> {
    let _capture = Capture;
    REGIONS.with(|regions| assert!(regions.borrow_mut().replace(Vec::new()).is_none()));
    query();
    let mut regions = REGIONS.with(|regions| regions.borrow_mut().take().unwrap());
    regions.sort_unstable();
    regions
}

#[test]
fn warm_treap_edits_and_cold_rebuild_keep_the_same_subtree_shape() {
    let seed = [
        (1, "Zeta", 10, 20),
        (2, "Bravo", 30, 40),
        (3, "Delta", 50, 60),
        (4, "alpha", 70, 80),
        (5, "Echo", 90, 100),
        (6, "Bravo", 110, 120),
    ];
    let host = install(&seed, None, None);
    let scope = request_scope();
    let principal = authenticate_operator(host.installed_schema(), &scope);
    let request = host.runtime().request(&principal, &scope);
    let query = || FindTitlePrefix {
        workspace: "main".into(),
        prefix: String::new(),
    };
    let index = request
        .query(query())
        .open_index::<TitlePrefixIndex>()
        .unwrap();
    request.query(query()).rebuild_index(&index).unwrap();

    rename_task(&host, 1, "Alpine", 11);
    delete_task(&host, 3, 12);
    create_task(&host, 7, "Charlie", 130, 140, 13);

    // An empty probe visits every subtree. Each interval's endpoints identify
    // its contiguous in-order roster, including the identities of tied keys.
    let observe = || {
        capture(|| {
            let result = request.query(query()).execute().unwrap();
            assert_eq!(keys(result.rows()), [1, 2, 4, 5, 6, 7]);
        })
    };
    let warm = observe();
    assert_eq!(warm.len(), 6);
    request.query(query()).evict_index(&index).unwrap();
    request.query(query()).rebuild_index(&index).unwrap();
    assert_eq!(observe(), warm);
    index.close();
}
