//! Live, committed, and query-page operator runtime trait implementations.

use std::sync::{Arc, Mutex};

use worth_query_decl::lowering::{FieldType, WorthQuery, WorthSettledRow};
use worth_query_runtime::{
    ChangesDriver, LiveFoldDriver, LiveId, LiveSettledDriver, LiveStats, QueryPlan,
    RawSettledFrame, RuntimeLive, RuntimeLiveGroup, RuntimeQueryPage,
};

use crate::disclose::DisclosedEntity;
use crate::live::{Frame, Live, LiveGroup};
use crate::query::QueryPage;
use crate::read::RowChange;
use crate::Error;

impl<E> RuntimeQueryPage for QueryPage<E> {
    fn runtime_plan(&self) -> QueryPlan {
        self.plan_inner()
    }
}

impl<P, Q: WorthQuery> RuntimeLive for Live<P, Q> {
    fn runtime_stats(&self) -> LiveStats {
        self.stats_inner()
    }
    fn runtime_id(&self) -> LiveId {
        self.id_inner()
    }
}

impl<P, Q: WorthQuery, K: FieldType + Ord> RuntimeLiveGroup for LiveGroup<P, Q, K> {
    fn runtime_stats(&self) -> LiveStats {
        self.stats_inner()
    }
    fn runtime_id(&self) -> LiveId {
        self.id_inner()
    }
}

pub(super) fn changes_driver(
    changes: crate::live::Changes,
) -> ChangesDriver<Frame<u64, Vec<RowChange>>> {
    let shared = Arc::new(Mutex::new(changes));
    let dirty_ref = Arc::clone(&shared);
    let boundary_ref = Arc::clone(&shared);
    ChangesDriver {
        rouse: Box::new(move |wake| dirty_ref.lock()?.rouse(wake)),
        next_boundary: Box::new(move || boundary_ref.lock()?.earliest_wake()),
        poll: Box::new(move || shared.lock()?.poll()),
    }
}

pub(super) fn fold_driver<T: Clone + Eq + Send + 'static>(
    live: crate::live::LiveFold<T>,
) -> LiveFoldDriver<Frame<T, T>, Frame<u64, Vec<RowChange>>> {
    let shared = Arc::new(Mutex::new(live));
    let dirty_ref = Arc::clone(&shared);
    let boundary_ref = Arc::clone(&shared);
    LiveFoldDriver {
        notifications: ChangesDriver {
            rouse: Box::new(move |wake| dirty_ref.lock()?.notifications().rouse(wake)),
            next_boundary: Box::new(move || boundary_ref.lock()?.notifications().earliest_wake()),
            poll: Box::new(|| Err(Error::unsupported("live_fold", "poll via LiveFold::poll"))),
        },
        poll: Box::new(move |work| shared.lock()?.poll(work)),
    }
}

pub(super) fn settled_driver<R: WorthSettledRow>(
    live: crate::live::LiveSettled<R>,
) -> LiveSettledDriver<R, DisclosedEntity<R>, Frame<u64, Vec<RowChange>>> {
    let shared = Arc::new(Mutex::new(live));
    let dirty_ref = Arc::clone(&shared);
    let boundary_ref = Arc::clone(&shared);
    let wake_ref = Arc::clone(&shared);
    LiveSettledDriver {
        notifications: ChangesDriver {
            rouse: Box::new(move |wake| dirty_ref.lock()?.notifications().rouse(wake)),
            next_boundary: Box::new(move || boundary_ref.lock()?.notifications().earliest_wake()),
            poll: Box::new(|| {
                Err(Error::unsupported(
                    "live_settled",
                    "poll via LiveSettled::poll",
                ))
            }),
        },
        next_wake: Box::new(move || wake_ref.lock().ok()?.next_wake()),
        poll: Box::new(move || {
            Ok(match shared.lock()?.poll()? {
                Frame::Reset(page) => RawSettledFrame::Reset((page.rows, page.gaps)),
                Frame::Delta(delta) => {
                    RawSettledFrame::Delta((delta.changed, delta.removed, delta.gaps))
                }
                Frame::Pending { until } => RawSettledFrame::Pending { until },
                Frame::Quiet => RawSettledFrame::Quiet,
            })
        }),
    }
}
