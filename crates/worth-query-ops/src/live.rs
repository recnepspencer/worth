//! Operator live handles (`Changes`, `LiveFold`, `LiveSettled`)
//! and live-query telemetry extensions.

use worth_exec::Work;
use worth_query_decl::lowering::{FieldType, SettledRef, WorthQuery, WorthSettledRow};
use worth_query_host::{DisclosedEntity, Error, Frame, LiveGroup, LivePage, RowChange};
use worth_query_runtime::{
    ChangesDriver, Gap, LiveFoldDriver, LiveId, LiveSettledDriver, LiveStats, RawSettledFrame,
    RuntimeLive, RuntimeLiveGroup,
};
use worth_signal::Tick;
use worth_value::Timestamp;

/// One principal's change stream over the branch its session stands on.
pub struct Changes {
    rouse: Box<dyn Fn(Box<dyn Fn() + Send + Sync + 'static>) -> Result<(), Error> + Send + Sync>,
    next_boundary: Box<dyn Fn() -> Result<Option<Timestamp>, Error> + Send + Sync>,
    poll: std::sync::Mutex<Box<dyn FnMut() -> Result<Frame<u64, Vec<RowChange>>, Error> + Send>>,
}

impl Changes {
    pub(crate) fn from_driver(driver: ChangesDriver<Frame<u64, Vec<RowChange>>>) -> Self {
        Self {
            rouse: driver.rouse,
            next_boundary: driver.next_boundary,
            poll: std::sync::Mutex::new(driver.poll),
        }
    }

    pub fn on_dirty(&self, wake: impl Fn() + Send + Sync + 'static) -> Result<(), Error> {
        (self.rouse)(Box::new(wake))
    }

    pub fn next_posture_boundary(&self) -> Result<Option<Timestamp>, Error> {
        (self.next_boundary)()
    }

    pub fn poll(&mut self) -> Result<Frame<u64, Vec<RowChange>>, Error> {
        (self.poll.get_mut()?)()
    }
}

/// Reactive relation-fold subscription following one root under a session's authority.
pub struct LiveFold<T> {
    notifications: Changes,
    poll: Box<dyn FnMut(&Work) -> Result<Frame<T, T>, Error> + Send>,
}

impl<T> LiveFold<T> {
    pub(crate) fn from_driver(
        driver: LiveFoldDriver<Frame<T, T>, Frame<u64, Vec<RowChange>>>,
    ) -> Self {
        Self {
            notifications: Changes::from_driver(driver.notifications),
            poll: driver.poll,
        }
    }

    pub fn notifications(&self) -> &Changes {
        &self.notifications
    }

    pub fn poll(&mut self, work: &Work) -> Result<Frame<T, T>, Error> {
        (self.poll)(work)
    }
}

/// Disclosed settled rows together with any undecided coverage gaps.
// v2-guard: plain-data
pub struct SettledPage<R: WorthSettledRow> {
    pub rows: Vec<(SettledRef<R>, DisclosedEntity<R>)>,
    pub gaps: Vec<Gap>,
}

impl<R: WorthSettledRow> std::fmt::Debug for SettledPage<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettledPage")
            .field("rows", &self.rows.len())
            .field("gaps", &self.gaps)
            .finish()
    }
}

impl<R: WorthSettledRow> SettledPage<R> {
    pub fn into_parts(self) -> (Vec<(SettledRef<R>, DisclosedEntity<R>)>, Vec<Gap>) {
        (self.rows, self.gaps)
    }

    pub fn complete(self) -> Result<Vec<(SettledRef<R>, DisclosedEntity<R>)>, Self> {
        if self.gaps.is_empty() {
            Ok(self.rows)
        } else {
            Err(self)
        }
    }
}

/// Incremental delta for a [`LiveSettled`] subscription.
// v2-guard: plain-data
pub struct SettledDelta<R: WorthSettledRow> {
    pub changed: Vec<(SettledRef<R>, DisclosedEntity<R>)>,
    pub removed: Vec<SettledRef<R>>,
    pub gaps: Vec<Gap>,
}

/// Reactive spatial/settled-row subscription with gap-sensitive invalidation.
pub struct LiveSettled<R: WorthSettledRow> {
    notifications: Changes,
    next_wake: Box<dyn Fn() -> Option<Tick> + Send + Sync>,
    poll: Box<dyn FnMut() -> Result<RawSettledFrame<R, DisclosedEntity<R>>, Error> + Send>,
}

impl<R: WorthSettledRow> LiveSettled<R> {
    pub(crate) fn from_driver(
        driver: LiveSettledDriver<R, DisclosedEntity<R>, Frame<u64, Vec<RowChange>>>,
    ) -> Self {
        Self {
            notifications: Changes::from_driver(driver.notifications),
            next_wake: driver.next_wake,
            poll: driver.poll,
        }
    }

    pub fn notifications(&self) -> &Changes {
        &self.notifications
    }

    pub fn next_wake(&self) -> Option<Tick> {
        (self.next_wake)()
    }

    pub fn poll(&mut self) -> Result<Frame<SettledPage<R>, SettledDelta<R>>, Error> {
        Ok(match (self.poll)()? {
            RawSettledFrame::Reset((rows, gaps)) => Frame::Reset(SettledPage { rows, gaps }),
            RawSettledFrame::Delta((changed, removed, gaps)) => Frame::Delta(SettledDelta {
                changed,
                removed,
                gaps,
            }),
            RawSettledFrame::Pending { until } => Frame::Pending { until },
            RawSettledFrame::Quiet => Frame::Quiet,
        })
    }
}

/// Telemetry and identifier extensions on [`LivePage`].
// v2-guard: law-trait
pub trait OpsLiveExt {
    fn stats(&self) -> LiveStats;
    fn id(&self) -> LiveId;
}

impl<P, Q: WorthQuery> OpsLiveExt for LivePage<P, Q> {
    fn stats(&self) -> LiveStats {
        self.runtime_stats()
    }
    fn id(&self) -> LiveId {
        self.runtime_id()
    }
}

/// Telemetry extension on [`LiveGroup`].
// v2-guard: law-trait
pub trait OpsLiveGroupExt {
    fn stats(&self) -> LiveStats;
    fn id(&self) -> LiveId;
}

impl<P, Q: WorthQuery, K: FieldType + Ord> OpsLiveGroupExt for LiveGroup<P, Q, K> {
    fn stats(&self) -> LiveStats {
        self.runtime_stats()
    }
    fn id(&self) -> LiveId {
        self.runtime_id()
    }
}
