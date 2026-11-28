//! An installed edge predicate must seek its actual Native index, including on misses.
use super::*;
use worth_query_host::facade::{
    application_entry::WorthQueryApplicationLiveLimits,
    primary_graph::WorthQueryApplicationWholeResultLiveOutcome,
};

#[test]
fn relation_field_equality_routes_empty_matching_and_deleted_edges_through_native_index() {
    let host = install(&[task(1, 1, "open", 1), task(2, 1, "open", 2)], &[]);
    let scope = request_scope();
    let principal = authenticate_operator(host.installed_schema(), &scope);
    let read = |strength| {
        let result = host
            .runtime()
            .request(&principal, &scope)
            .query(StrengthIntent {
                project: 1,
                strength,
            })
            .execute()
            .unwrap();
        assert!(
            result
                .receipt()
                .inspect()
                .observation()
                .and_then(|observation| observation.relation_field_index_generations().next())
                .is_some(),
            "the read has to carry its genuine Native index generation"
        );
        result.rows().iter().map(|row| row.key).collect::<Vec<_>>()
    };
    assert!(read(7).is_empty());
    let mut subscription = host
        .runtime()
        .request(&principal, &scope)
        .query(StrengthIntent {
            project: 1,
            strength: 7,
        })
        .subscribe_whole_result(WorthQueryApplicationLiveLimits::bounded(64, 64))
        .unwrap();
    assert!(subscription.initial().unwrap().rows().is_empty());
    for (operation, expected) in [(2, &[1_u64][..]), (3, &[][..])] {
        run_mutate(
            &host,
            MutateBoard {
                project: 1,
                op: operation,
                task: 1,
                other: 2,
                text: String::new(),
            },
            u64::from(operation),
        );
        assert_eq!(read(7), expected);
        let live = subscription
            .next(&host.runtime().request(&principal, &scope))
            .unwrap();
        let WorthQueryApplicationWholeResultLiveOutcome::Delivered(update) = live else {
            panic!("expected the equality membership change to wake the subscription: {live:?}");
        };
        assert_eq!(
            update
                .snapshot()
                .rows()
                .iter()
                .map(|row| row.key)
                .collect::<Vec<_>>(),
            expected
        );
        assert!(read(8).is_empty());
    }
}

mod reopen;

pub(super) mod source;
