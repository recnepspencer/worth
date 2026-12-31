//! Measurements from the caller's own live poll, without retaining its data.

use std::collections::BTreeMap;

use worth_query_host::{Aggregate, Frame, GroupDelta, QueryPage, RowDelta};
use worth_query_ops::{LiveStats, OpsQueryPageExt, QueryPlan};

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

/// Work of the last evaluation in the measured interval, not a cumulative total.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LiveWork {
    pub last_rows_touched: u64,
    pub last_buckets_touched: u64,
    pub fold_work: u64,
    pub used_bulk_rebuild: bool,
}

/// Sample the same handle's stats before and after one poll. Both constructors
/// return `None` if either cumulative counter went backwards. The samples
/// cannot establish handle identity or attribute a wake to a particular edit.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LiveReport {
    pub wakes_delivered: u64,
    pub evaluations: u64,
    pub work: Option<LiveWork>,
    pub frame: LiveFrame,
}

impl LiveReport {
    /// Summarize a delivered page, including its plan only on reset. A fold
    /// can move without delivering any row deltas.
    #[cfg_attr(doc, doc = include_str!("../tests/suite/live_report_requires_a_page_frame.md"))]
    pub fn from_frame<E>(
        before: LiveStats,
        after: LiveStats,
        frame: &Frame<QueryPage<E>, Vec<RowDelta<E>>>,
    ) -> Option<Self> {
        let delivery = match frame {
            Frame::Reset(page) => LiveFrame::PageReset {
                rows: page.rows().len(),
                plan: page.plan(),
            },
            Frame::Delta(changes) => page_delta(changes),
            Frame::Pending { .. } => LiveFrame::Pending,
            Frame::Quiet => LiveFrame::Quiet,
        };
        Self::measure(before, after, delivery)
    }

    /// Summarize delivered buckets without inspecting their keys or aggregates.
    pub fn from_groups<K>(
        before: LiveStats,
        after: LiveStats,
        frame: &Frame<BTreeMap<K, Aggregate>, Vec<GroupDelta<K>>>,
    ) -> Option<Self> {
        let delivery = match frame {
            Frame::Reset(groups) => LiveFrame::GroupReset {
                buckets: groups.len(),
            },
            Frame::Delta(changes) => {
                let (mut upserts, mut removes) = (0, 0);
                for change in changes {
                    match change {
                        GroupDelta::Upsert { .. } => upserts += 1,
                        GroupDelta::Remove { .. } => removes += 1,
                    }
                }
                LiveFrame::GroupDelta { upserts, removes }
            }
            Frame::Pending { .. } => LiveFrame::Pending,
            Frame::Quiet => LiveFrame::Quiet,
        };
        Self::measure(before, after, delivery)
    }

    fn measure(before: LiveStats, after: LiveStats, frame: LiveFrame) -> Option<Self> {
        let evaluations = after.evaluations.checked_sub(before.evaluations)?;
        Some(Self {
            wakes_delivered: after.wakes_delivered.checked_sub(before.wakes_delivered)?,
            evaluations,
            work: (evaluations != 0).then_some(LiveWork {
                last_rows_touched: after.last_rows_touched,
                last_buckets_touched: after.last_buckets_touched,
                fold_work: after.fold_work,
                used_bulk_rebuild: after.used_bulk_rebuild,
            }),
            frame,
        })
    }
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
