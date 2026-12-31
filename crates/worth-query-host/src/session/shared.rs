//! A session's most recent successful point-page rebuild. Subscriptions,
//! wake accounting, authority checks, pacing, delivery and diff baselines
//! stay independent. The cache retains neither a view nor a history pin.

use std::sync::{Arc, Mutex, OnceLock};

use worth_authz::SortKey;
use worth_id::EntityId;
use worth_query_decl::lowering::QueryParam;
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
    point: Arc<Point>,
}

pub(crate) type PageRows = Arc<[(EntityId, Slots)]>;

/// Only the positions may be shared. A caller can observe the addresses
/// and reference counts of values handed to its decoder or iterator.
pub(crate) fn changed_fields<'a>(
    before: &'a Slots,
    after: &'a Slots,
) -> impl Iterator<Item = usize> + 'a {
    (0..before.len().max(after.len())).filter(|&at| {
        before.get(at).and_then(Option::as_ref) != after.get(at).and_then(Option::as_ref)
    })
}

/// An unfolded result small enough to need neither a ranking tree nor a
/// reverse index. Keep the last disclosure itself as the patch key: the
/// last evaluation need not have been the last delivery. Never link to
/// the previous Point (a slow poller must not retain a chain of pages).
pub(crate) struct Point {
    pub(crate) rows: PageRows,
    pub(crate) key: Option<SortKey>,
    pub(crate) plan: QueryPlan,
    pub(crate) patch: OnceLock<(PageRows, Box<[usize]>)>,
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

    pub(crate) fn lookup(&self) -> Option<Arc<Point>> {
        let slot = self.shared.0.lock().ok()?;
        let entry = slot.as_ref()?;
        (entry.key == self.key && same_params(&entry.params, self.params))
            .then(|| entry.point.clone())
    }

    pub(crate) fn remember(self, point: Arc<Point>) {
        if let Ok(mut slot) = self.shared.0.lock() {
            *slot = Some(Entry {
                key: self.key,
                params: self.params.to_vec(),
                point,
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
