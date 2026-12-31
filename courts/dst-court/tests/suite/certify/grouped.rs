//! A grouped fold a reader keeps live, judged by Fresh-View Equivalence:
//! held immediate, the buckets its frames build equal, after every poll,
//! the buckets a fresh grouping's first frame delivers.

use std::collections::BTreeMap;

use worth_query_decl::lowering::{Declares, FieldRef, ProgramScope, Query, WorthQuery};
use worth_query_host::{Aggregate, Frame, GroupDelta, LiveGroup, Pace, Session};
use worth_query_ops::{LiveStats, OpsLiveGroupExt};

use super::lens::{cost, e};

/// The key a query's rows are grouped by, and the field each group folds.
pub type By<Q> = (
    FieldRef<<Q as WorthQuery>::From, i64>,
    FieldRef<<Q as WorthQuery>::From, i64>,
);

/// What one judgment of a grouped fold saw.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Buckets {
    /// What its poll told.
    pub told: String,
    pub groups: BTreeMap<i64, Aggregate>,
    pub stats: LiveStats,
}

pub struct Groups<P: ProgramScope, Q: WorthQuery> {
    live: LiveGroup<P, Q, i64>,
    held: BTreeMap<i64, Aggregate>,
    by: By<Q>,
}

impl<P: ProgramScope + Declares<Query, Q>, Q: WorthQuery> Groups<P, Q> {
    pub fn open(reader: &Session<P>, query: Q, by: By<Q>) -> Result<Self, String> {
        let live = grouped(reader, query, by)?;
        live.live().on_dirty(|| {}).map_err(e)?;
        Ok(Self {
            live,
            held: BTreeMap::new(),
            by,
        })
    }

    pub fn by(&self) -> By<Q> {
        self.by
    }

    pub fn stats(&self) -> LiveStats {
        self.live.stats()
    }

    /// Polls once and judges the buckets held against a fresh grouping.
    pub fn judge(&mut self, reader: &Session<P>, query: Q) -> Result<Buckets, String> {
        let told = match self.live.poll().map_err(e)? {
            Frame::Reset(groups) => {
                self.held = groups;
                format!("reset {:?}", self.held)
            }
            Frame::Delta(deltas) => {
                for delta in &deltas {
                    match delta {
                        GroupDelta::Upsert { key, aggregate } => {
                            self.held.insert(*key, *aggregate);
                        }
                        GroupDelta::Remove { key } => {
                            self.held.remove(key);
                        }
                    }
                }
                format!("delta {deltas:?}")
            }
            Frame::Pending { until } => format!("pending {until:?}"),
            Frame::Quiet => "quiet".to_owned(),
        };
        let groups = fresh(reader, query, self.by)?;
        match groups == self.held {
            true => Ok(Buckets {
                told,
                groups,
                stats: cost(self.live.stats()),
            }),
            false => Err(format!(
                "fresh view: the grouped fold built {:?}, a fresh one {groups:?}",
                self.held
            )),
        }
    }
}

/// The buckets a fresh grouping of `query` by `by` delivers first.
pub fn fresh<P: ProgramScope + Declares<Query, Q>, Q: WorthQuery>(
    reader: &Session<P>,
    query: Q,
    by: By<Q>,
) -> Result<BTreeMap<i64, Aggregate>, String> {
    match grouped(reader, query, by)?.poll().map_err(e)? {
        Frame::Reset(groups) => Ok(groups),
        other => Err(format!(
            "fresh view: a fresh grouping's first poll delivered {other:?}"
        )),
    }
}

fn grouped<P: ProgramScope + Declares<Query, Q>, Q: WorthQuery>(
    reader: &Session<P>,
    query: Q,
    (key, field): By<Q>,
) -> Result<LiveGroup<P, Q, i64>, String> {
    let live = reader.live(query, Pace::immediate()).map_err(e)?;
    Ok(live.grouped(key, field))
}
