//! A session's most recent successful point-page rebuild. Subscriptions,
//! wake accounting, authority checks, pacing, delivery and diff baselines
//! stay independent. The cache retains neither a view nor a history pin.

use std::sync::{Arc, Mutex};

use worth_authz::RowRef;
use worth_query_decl::QueryParam;
use worth_relational::Reader;

use crate::disclose::Slots;
use crate::home::Mark;
use crate::query::QueryPlan;

#[derive(Default)]
pub(crate) struct SharedPage(Mutex<Option<Entry>>);

#[derive(PartialEq)]
struct Key {
    reader: Reader,
    query: &'static str,
    from: Mark,
    to: Mark,
    previous_len: usize,
}

struct Entry {
    key: Key,
    params: Vec<QueryParam>,
    rows: Vec<(RowRef, Slots)>,
    plan: QueryPlan,
}

pub(crate) struct Transition<'a> {
    shared: Arc<SharedPage>,
    key: Key,
    params: &'a [QueryParam],
}

impl<'a> Transition<'a> {
    // Both marks include branch, commit and disclosure fingerprint. Refuse
    // to cross a switch or posture change. The previous size determines
    // the density budget. Share only point results, never an unbounded scan.
    pub(crate) fn new(
        shared: Arc<SharedPage>,
        reader: Reader,
        query: &'static str,
        params: &'a [QueryParam],
        from: Mark,
        to: Mark,
        previous_len: usize,
    ) -> Option<Self> {
        (previous_len <= 1 && from.branch == to.branch && from.posture == to.posture && from != to)
            .then_some(Self {
                shared,
                key: Key {
                    reader,
                    query,
                    from,
                    to,
                    previous_len,
                },
                params,
            })
    }

    pub(crate) fn lookup(&self) -> Option<(Vec<(RowRef, Slots)>, QueryPlan)> {
        let slot = self.shared.0.lock().ok()?;
        let entry = slot.as_ref()?;
        (entry.key == self.key && same_params(&entry.params, self.params))
            .then(|| (entry.rows.clone(), entry.plan))
    }

    pub(crate) fn remember(self, rows: Vec<(RowRef, Slots)>, plan: QueryPlan) {
        if let Ok(mut slot) = self.shared.0.lock() {
            *slot = Some(Entry {
                key: self.key,
                params: self.params.to_vec(),
                rows,
                plan,
            });
        }
    }
}

fn same_params(a: &[QueryParam], b: &[QueryParam]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|pair| match pair {
            (QueryParam::Scalar(a), QueryParam::Scalar(b)) => a == b,
            (QueryParam::In(a), QueryParam::In(b)) => a == b,
            (QueryParam::Scalar(_), QueryParam::In(_))
            | (QueryParam::In(_), QueryParam::Scalar(_)) => false,
        })
}
