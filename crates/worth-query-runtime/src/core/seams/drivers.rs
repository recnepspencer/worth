//! Closure-backed driver structs and state tokens bridging `worth-query-host`
//! live/signed-merge implementations into `worth-query-ops` without duplicating
//! engine logic or exposing internal handles on `worth-query-host`.

use std::sync::Weak;

use worth_exec::Work;
use worth_home::{CommitPreview, SignedPlan};
use worth_id::EntityId;
use worth_merge::ApprovalDigest;
use worth_query_decl::lowering::{SettledRef, WorthSettledRow};
use worth_relational::Reader;
use worth_signal::Tick;
use worth_value::{Timestamp, Value};

use crate::{Core, Error, Gap};

/// Closure driver backing `worth_query_ops::Changes`.
// v2-guard: plain-data
pub struct ChangesDriver<Frame> {
    pub rouse: Box<dyn Fn(Box<dyn Fn() + Send + Sync>) -> Result<(), Error> + Send + Sync>,
    pub next_boundary: Box<dyn Fn() -> Result<Option<Timestamp>, Error> + Send + Sync>,
    pub poll: Box<dyn FnMut() -> Result<Frame, Error> + Send>,
}

/// Closure driver backing `worth_query_ops::LiveFold<T>`.
// v2-guard: plain-data
pub struct LiveFoldDriver<Frame, ChangesFrame> {
    pub notifications: ChangesDriver<ChangesFrame>,
    pub poll: Box<dyn FnMut(&Work) -> Result<Frame, Error> + Send>,
}

/// Decoded settled-page payload crossed between `worth-query-host` and `worth-query-ops`.
pub type RawSettledPage<R, D> = (Vec<(SettledRef<R>, D)>, Vec<Gap>);

/// Decoded settled-delta payload crossed between `worth-query-host` and `worth-query-ops`.
pub type RawSettledDelta<R, D> = (Vec<(SettledRef<R>, D)>, Vec<SettledRef<R>>, Vec<Gap>);

/// Poll result of a live settled subscription.
pub enum RawSettledFrame<R: WorthSettledRow, D> {
    Reset(RawSettledPage<R, D>),
    Delta(RawSettledDelta<R, D>),
    Pending { until: Tick },
    Quiet,
}

/// Closure driver backing `worth_query_ops::LiveSettled<R>`.
// v2-guard: plain-data
pub struct LiveSettledDriver<R: WorthSettledRow, D, ChangesFrame> {
    pub notifications: ChangesDriver<ChangesFrame>,
    pub next_wake: Box<dyn Fn() -> Option<Tick> + Send + Sync>,
    pub poll: Box<dyn FnMut() -> Result<RawSettledFrame<R, D>, Error> + Send>,
}

/// Internal candidate state carried inside `worth_query_ops::SignedMergePlan`.
// v2-guard: plain-data
pub struct SignedPlanState {
    pub core: Weak<Core>,
    pub publisher: Reader,
    pub candidate: SignedPlan,
    pub slots: Vec<Option<Value>>,
    pub subject: EntityId,
    pub ticket: [u8; 32],
}

/// Internal staged preview carried inside `worth_query_ops::StagedSignedMerge`.
// v2-guard: plain-data
pub struct StagedSignedState {
    pub preview: Box<CommitPreview>,
    pub digest: ApprovalDigest,
    pub ticket: [u8; 32],
}
