//! Measurements of the application's own live query, without retaining
//! any of its data.

use worth_query_host::{
    Error as HostError, FieldType, Frame, GroupDelta, GroupFrame, Grouped, Live, LiveStats,
    PageFrame, Paged, QueryPlan, RowDelta, Unfolded, WorthQuery,
};

use crate::panel::Panel;

/// What the poll delivered. A reset replaces the view; it is not a set of enters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LiveFrame {
    PageReset {
        rows: usize,
        plan: QueryPlan,
    },
    PageDelta {
        enters: usize,
        updates: usize,
        leaves: usize,
        patched_fields: usize,
    },
    GroupReset {
        buckets: usize,
    },
    GroupDelta {
        upserts: usize,
        removes: usize,
    },
    Pending,
    Quiet,
}

/// Work of the last evaluation in the measured interval, not a cumulative
/// total: what [`LiveStats`] counts for this query alone. A page that took
/// its rows from a sibling of its session reports the same rebuild as one
/// that read them, since telling them apart would tell of hidden commits.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LiveWork {
    pub last_rows_touched: u64,
    pub last_buckets_touched: u64,
    pub fold_work: u64,
    pub used_bulk_rebuild: bool,
}

/// What one poll of a [`SampledLive`] delivered and cost, with every wake
/// since the poll before it: the one that scheduled this poll included. It
/// does not attribute a wake to a particular edit.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LiveReport {
    pub wakes_delivered: u64,
    pub evaluations: u64,
    pub work: Option<LiveWork>,
    pub frame: LiveFrame,
}

/// A live query whose every poll also answers a [`LiveReport`]. It owns the
/// handle, so a sample never outlives it: a query folded, replaced or
/// opened by another session is another handle, sampled from its start.
///
/// The counts run from the last poll, so the wake that scheduled this one
/// is in them. A refused poll reports nothing, and the next counts from the
/// refusal; a poll that follows the session onto another branch counts none
/// of the wakes of the branch it left.
pub struct SampledLive<P, Q: WorthQuery, F = Unfolded> {
    live: Live<P, Q, F>,
    last: LiveStats,
}

impl<P, Q: WorthQuery, F> SampledLive<P, Q, F> {
    /// Samples `live` from now on.
    pub fn new(live: Live<P, Q, F>) -> Self {
        let last = live.stats();
        Self { live, last }
    }

    /// The handle, for its callbacks, identifier and fold; poll it here.
    pub fn live(&self) -> &Live<P, Q, F> {
        &self.live
    }

    fn sample<T>(
        &mut self,
        poll: impl FnOnce(&mut Live<P, Q, F>) -> Result<T, HostError>,
        delivery: impl FnOnce(&T) -> LiveFrame,
    ) -> Result<(T, LiveReport), HostError> {
        let (branch, left) = (self.live.branch(), self.live.stats());
        let polled = poll(&mut self.live);
        let after = self.live.stats();
        let last = std::mem::replace(&mut self.last, after);
        let frame = polled?;
        let before = match self.live.branch() == branch {
            true => last,
            false => left,
        };
        let report = LiveReport::measure(before, after, delivery(&frame));
        Ok((frame, report))
    }
}

impl<P, Q: WorthQuery, F: Paged> SampledLive<P, Q, F> {
    /// Polls the page once: its frame as [`Live::poll`] delivers it, and
    /// what that took. A raw record is no frame, nor a report of one.
    #[cfg_attr(doc, doc = include_str!("../tests/suite/live_report_requires_a_live_query.md"))]
    pub fn poll(&mut self) -> Result<(PageFrame<Q::From>, LiveReport), HostError> {
        self.sample(Live::<P, Q, F>::poll, |frame| match frame {
            Frame::Reset(page) => LiveFrame::PageReset {
                rows: page.rows().len(),
                plan: page.plan(),
            },
            Frame::Delta(changes) => page_delta(changes),
            Frame::Pending { .. } => LiveFrame::Pending,
            Frame::Quiet => LiveFrame::Quiet,
        })
    }
}

impl<P, Q: WorthQuery, K: FieldType + Ord> SampledLive<P, Q, Grouped<K>> {
    /// Polls the groups once, as [`Self::poll`] does a page; the report
    /// counts buckets and carries no key or aggregate.
    pub fn poll_groups(&mut self) -> Result<(GroupFrame<K>, LiveReport), HostError> {
        self.sample(Live::<P, Q, Grouped<K>>::poll, |frame| match frame {
            Frame::Reset(groups) => LiveFrame::GroupReset {
                buckets: groups.len(),
            },
            Frame::Delta(changes) => group_delta(changes),
            Frame::Pending { .. } => LiveFrame::Pending,
            Frame::Quiet => LiveFrame::Quiet,
        })
    }
}

impl LiveReport {
    fn measure(before: LiveStats, after: LiveStats, frame: LiveFrame) -> Self {
        let evaluations = after.evaluations.saturating_sub(before.evaluations);
        Self {
            wakes_delivered: (after.wakes_delivered).saturating_sub(before.wakes_delivered),
            evaluations,
            work: (evaluations != 0).then_some(LiveWork {
                last_rows_touched: after.last_rows_touched,
                last_buckets_touched: after.last_buckets_touched,
                fold_work: after.fold_work,
                used_bulk_rebuild: after.used_bulk_rebuild,
            }),
            frame,
        }
    }

    /// The report as a table: the frame's own counts, its plan only on a
    /// page's reset, and the work only of a poll that evaluated.
    pub fn panel(&self) -> Panel {
        let mut rows = vec![
            row("wakes delivered", self.wakes_delivered),
            row("evaluations", self.evaluations),
        ];
        rows.extend(self.frame.measures());
        if let Some(work) = self.work {
            rows.extend([
                row("last rows touched", work.last_rows_touched),
                row("last buckets touched", work.last_buckets_touched),
                row("fold work", work.fold_work),
                row("used bulk rebuild", work.used_bulk_rebuild),
            ]);
        }
        Panel::new("Live poll", &["measure", "value"], rows)
    }
}

impl LiveFrame {
    fn measures(self) -> Vec<Vec<String>> {
        match self {
            Self::PageReset { rows, plan } => {
                let path = match plan {
                    QueryPlan::Scan => "Scan".to_owned(),
                    QueryPlan::Ordered { index } => format!("Ordered: {index}"),
                };
                vec![
                    row("frame", "Reset"),
                    row("reset rows", rows),
                    row("page plan at reset", path),
                ]
            }
            Self::PageDelta {
                enters,
                updates,
                leaves,
                patched_fields,
            } => vec![
                row("frame", "Delta"),
                row("enters", enters),
                row("updates", updates),
                row("leaves", leaves),
                row("patched fields", patched_fields),
            ],
            Self::GroupReset { buckets } => {
                vec![row("frame", "Reset"), row("reset buckets", buckets)]
            }
            Self::GroupDelta { upserts, removes } => vec![
                row("frame", "Delta"),
                row("bucket upserts", upserts),
                row("bucket removes", removes),
            ],
            Self::Pending => vec![row("frame", "Pending")],
            Self::Quiet => vec![row("frame", "Quiet")],
        }
    }
}

fn row(measure: &str, value: impl std::fmt::Display) -> Vec<String> {
    vec![measure.to_owned(), value.to_string()]
}

fn page_delta<E>(changes: &[RowDelta<E>]) -> LiveFrame {
    let (mut enters, mut updates, mut leaves, mut patched_fields) = (0, 0, 0, 0);
    for change in changes {
        match change {
            RowDelta::Enter { .. } => enters += 1,
            RowDelta::Leave(_) => leaves += 1,
            RowDelta::Update { fields, .. } => {
                updates += 1;
                patched_fields += fields.len();
            }
        }
    }
    LiveFrame::PageDelta {
        enters,
        updates,
        leaves,
        patched_fields,
    }
}

fn group_delta<K>(changes: &[GroupDelta<K>]) -> LiveFrame {
    let (mut upserts, mut removes) = (0, 0);
    for change in changes {
        match change {
            GroupDelta::Upsert { .. } => upserts += 1,
            GroupDelta::Remove { .. } => removes += 1,
        }
    }
    LiveFrame::GroupDelta { upserts, removes }
}
