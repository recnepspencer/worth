//! A change in coverage matters even when the spatial answer stays empty.
use super::{demand::Demand, Changes, Frame, Pace};
use crate::{
    lifecycle::FrontDoorOp, schema::aspect_id, Error, Gap, IndexProbe, PinnedSnapshot, Session,
    SettledPage, SettledView,
};
use std::collections::BTreeMap;
use worth_authz::DisclosedField;
use worth_query_decl::{Declares, Index, SettledRef, WorthIndex, WorthSettledRow};
use worth_relational::WatchFootprint;

/// Replace the coverage list and apply the changed rows by identity.
// v2-guard: plain-data
pub struct SettledDelta<R: WorthSettledRow> {
    pub changed: Vec<SettledView<R>>,
    pub removed: Vec<SettledRef<R>>,
    pub gaps: Vec<Gap>,
}

type Evaluate<R> = dyn Fn(&Changes) -> Result<SettledPage<R>, Error> + Send + Sync;
type Visible<R> = BTreeMap<SettledRef<R>, Vec<Option<DisclosedField>>>;
pub struct LiveSettled<R: WorthSettledRow> {
    changes: Changes,
    demand: Demand,
    evaluate: Box<Evaluate<R>>,
    seen: Option<(Visible<R>, Vec<Gap>)>,
}

impl<P> Session<P> {
    pub fn live_settled<I: WorthIndex<On: WorthSettledRow>>(
        &self,
        probe: IndexProbe,
        pace: Pace,
    ) -> Result<LiveSettled<I::On>, Error>
    where
        P: Declares<Index, I>,
    {
        self.core.admit(FrontDoorOp::Live)?;
        let mut changes = self.changes()?;
        let name = I::INDEX.name();
        let index = self.core.lowered.index(name)?;
        let layout = self.core.lowered.layout(index.table)?;
        let producer = self
            .core
            .program
            .parts()
            .path_producers
            .iter()
            .find(|p| p.row == I::On::SETTLED)
            .ok_or(Error::Undeclared { name })?;
        let mut watch =
            WatchFootprint::new().with(index.table, aspect_id(producer.name(), "status", 0));
        for slot in &layout.slots {
            watch = watch.with(index.table, slot.aspect);
        }
        changes.cursor.narrow(watch)?;
        Ok(LiveSettled {
            changes,
            demand: Demand::new(pace),
            evaluate: Box::new(move |changes| {
                PinnedSnapshot::<P>::head(
                    changes.cursor.core(),
                    changes.cursor.branch(),
                    changes.cursor.reader(),
                )?
                .settled::<I>(&probe)
            }),
            seen: None,
        })
    }
}
impl<R: WorthSettledRow> LiveSettled<R> {
    pub fn notifications(&self) -> &Changes {
        &self.changes
    }
    pub fn next_wake(&self) -> Option<worth_signal::Tick> {
        self.demand.next_wake()
    }
    pub fn poll(&mut self) -> Result<Frame<SettledPage<R>, SettledDelta<R>>, Error> {
        let awaiting = self.seen.is_none() && self.demand.awaiting_authority()?;
        let (moved, plan) = super::Live::<(), R>::drive(
            &mut self.changes,
            self.seen.is_none() && !awaiting,
            awaiting,
        )?;
        if moved.posture() || moved.lagged > 0 {
            self.seen = None;
        }
        self.demand.poll(self.changes.cursor.core(), plan, || {
            let page = (self.evaluate)(&self.changes)?;
            let rows: Visible<R> = page
                .rows
                .iter()
                .map(|v| (v.id(), v.row.slots().clone()))
                .collect();
            let old = self.seen.replace((rows, page.gaps.clone()));
            let Some((mut old, gaps)) = old else {
                return Ok(Some(Frame::Reset(page)));
            };
            let changed: Vec<_> = page
                .rows
                .into_iter()
                .filter(|v| old.remove(&v.id()).as_ref() != Some(v.row.slots()))
                .collect();
            if changed.is_empty() && old.is_empty() && gaps == page.gaps {
                return Ok(Some(Frame::Quiet));
            }
            Ok(Some(Frame::Delta(SettledDelta {
                changed,
                removed: old.into_keys().collect(),
                gaps: page.gaps,
            })))
        })
    }
}
