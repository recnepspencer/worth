//! One call's work ledger as drawer rows, and authorization work summed by
//! evaluating owner across the kept rows.
use std::collections::BTreeMap;

use worth_query_host::facade::diagnostics::WorkLedgerSummary;

/// One counted unit of declared work.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LedgerRow {
    pub work: &'static str,
    pub declaration: String,
    pub count: u64,
}

/// Authorization work one owner did, summed over several ledgers.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AuthorizationWork {
    pub owner: String,
    pub paths_evaluated: u64,
    pub edges_inspected: u64,
    pub index_entries_read: u64,
    /// Steps that walked live because their closure was over budget.
    pub index_fallbacks: u64,
    pub verdicts_reused: u64,
}

/// Every nonzero count in `ledger`, authorization work included.
pub fn ledger_rows(ledger: &WorkLedgerSummary) -> Vec<LedgerRow> {
    let mut rows = Vec::new();
    let named = [
        ("invariant eval", &ledger.invariant_evals),
        ("index update", &ledger.managed_index_updates),
        ("producer eval", &ledger.producer_evals),
        ("producer cut-off", &ledger.producer_early_cutoffs),
        ("reading compute", &ledger.reading_computes),
        ("reading cache hit", &ledger.reading_cache_hits),
    ];
    for (work, counts) in named.into_iter().chain(authorization(ledger)) {
        for (declaration, &count) in counts.iter().filter(|(_, count)| **count > 0) {
            rows.push(LedgerRow { work, declaration: declaration.clone(), count });
        }
    }
    for ((stage, node), &count) in &ledger.signal_node_evals {
        let declaration = stage.as_ref().map_or_else(|| node.clone(), |stage| format!("{stage}/{node}"));
        rows.push(LedgerRow { work: "signal node eval", declaration, count });
    }
    rows
}

/// Authorization work in `ledgers`, by evaluating owner.
pub fn authorization_work<'a>(
    ledgers: impl IntoIterator<Item = &'a WorkLedgerSummary>,
) -> Vec<AuthorizationWork> {
    let mut owners: BTreeMap<String, AuthorizationWork> = BTreeMap::new();
    for ledger in ledgers {
        for ((_, counts), counter) in authorization(ledger).into_iter().zip(COUNTERS) {
            for (owner, count) in counts {
                let entry = owners.entry(owner.clone()).or_insert_with(|| AuthorizationWork {
                    owner: owner.clone(),
                    ..AuthorizationWork::default()
                });
                *counter(entry) += count;
            }
        }
    }
    owners.into_values().collect()
}

/// Where each of [`authorization`]'s counts is summed, in the same order.
const COUNTERS: [fn(&mut AuthorizationWork) -> &mut u64; 5] = [
    |work| &mut work.paths_evaluated,
    |work| &mut work.edges_inspected,
    |work| &mut work.index_entries_read,
    |work| &mut work.index_fallbacks,
    |work| &mut work.verdicts_reused,
];

fn authorization(ledger: &WorkLedgerSummary) -> [(&'static str, &BTreeMap<String, u64>); 5] {
    [
        ("auth path eval", &ledger.authorization_paths_evaluated),
        ("auth edge inspected", &ledger.authorization_edges_inspected),
        ("auth closure entry read", &ledger.authorization_index_entries_read),
        ("auth live-walk fallback", &ledger.authorization_index_fallbacks),
        ("auth verdict reused", &ledger.authorization_verdicts_reused),
    ]
}
