//! A change in coverage matters even when the spatial answer stays empty.
//! Settled rows follow the branch as a query's rows do: an evaluation reads
//! only those changed since the last one, unless too many did.
use super::{admitted::changed, demand::Demand, Changes, Frame, Pace};
use crate::{
    disclose::{DisclosedEntity, Slots},
    home::{again, Mark},
    read::{Gap, Partition, SettledPage},
    Error, Session,
};
use std::collections::BTreeMap;
use worth_id::EntityId;
use worth_query_decl::lowering::RawIndexProbe;
use worth_query_decl::lowering::{Declares, Index, SettledRef, WorthIndex, WorthSettledRow};

/// Replace the coverage list and apply the changed rows by identity.
// v2-guard: plain-data
pub(crate) struct SettledDelta<R: WorthSettledRow> {
    pub changed: Vec<(SettledRef<R>, DisclosedEntity<R>)>,
    pub removed: Vec<SettledRef<R>>,
    pub gaps: Vec<Gap>,
}

/// The rows re-read, or `None` for every row, and the page among them.
type Read<R> = (Mark, Option<Vec<EntityId>>, SettledPage<R>);
type Evaluate<R> = dyn Fn(&Changes, Option<(Mark, usize)>) -> Result<Read<R>, Error> + Send + Sync;

/// What the last frame left the consumer holding.
struct Held<R: WorthSettledRow> {
    at: Mark,
    rows: BTreeMap<EntityId, (SettledRef<R>, Slots)>,
    gaps: Vec<Gap>,
}

pub(crate) struct LiveSettled<R: WorthSettledRow> {
    changes: Changes,
    demand: Demand,
    evaluate: Box<Evaluate<R>>,
    held: Option<Held<R>>,
}

impl<P: worth_query_decl::lowering::ProgramScope> Session<P> {
    #[inline]
    pub(crate) fn live_settled_inner<I: WorthIndex<On: WorthSettledRow>>(
        &self,
        probe: RawIndexProbe,
        pace: Pace,
    ) -> Result<LiveSettled<I::On>, Error>
    where
        P: Declares<Index, I>,
    {
        self.inner.live_settled::<I>(probe, pace)
    }
}

impl crate::session::SessionCore {
    fn live_settled<I: WorthIndex<On: WorthSettledRow>>(
        &self,
        probe: RawIndexProbe,
        pace: Pace,
    ) -> Result<LiveSettled<I::On>, Error> {
        self.core.require_open()?;
        let mut changes = self.changes()?;
        let name = I::INDEX.name();
        let watched = Partition::of(&self.core.lowered, name, &probe)?.watched();
        changes.cursor.narrow(watched)?;
        Ok(LiveSettled {
            changes,
            demand: Demand::new(pace),
            evaluate: Box::new(move |changes, held| {
                let cursor = &changes.cursor;
                let snapshot =
                    crate::read::PinnedCore::head(cursor.core(), cursor.branch(), cursor.reader())?;
                let pinned = snapshot.pinned()?;
                let partition = Partition::of(&pinned.core.lowered, name, &probe)?;
                again(|| {
                    let (posture, view) = pinned.answer()?;
                    pinned.release_after(&view, || {
                        let reread = match held {
                            Some((at, rows)) => {
                                changed((pinned, &view), &partition.rows_watched(), at, rows)?
                            }
                            None => None,
                        };
                        let page =
                            partition.page(&view, reread.as_deref(), &mut Default::default())?;
                        let at = Mark {
                            branch: pinned.branch(),
                            commit: pinned.commit(),
                            posture,
                        };
                        Ok((at, reread, page))
                    })
                })
            }),
            held: None,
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
        let awaiting = self.held.is_none() && self.demand.awaiting_authority()?;
        let (wake, plan) = super::Live::<(), R>::drive(
            &mut self.changes,
            self.held.is_none() && !awaiting,
            awaiting,
        )?;
        if wake.owed.posture() {
            self.held = None;
        }
        let answer = self.demand.poll(self.changes.cursor.core(), plan, || {
            let held = self.held.as_ref().map(|held| (held.at, held.rows.len()));
            let (at, reread, page) = (self.evaluate)(&self.changes, held)?;
            let kept = |(id, row): &(SettledRef<R>, DisclosedEntity<R>)| (*id, row.slots().clone());
            let Some(mut held) = self.held.take() else {
                self.held = Some(Held {
                    at,
                    rows: page.rows.iter().map(|v| (v.0.id(), kept(v))).collect(),
                    gaps: page.gaps.clone(),
                });
                return Ok(Some(Frame::Reset(page)));
            };
            let mut gone = match reread {
                None => std::mem::take(&mut held.rows),
                Some(rows) => (rows.iter())
                    .filter_map(|row| held.rows.remove_entry(row))
                    .collect(),
            };
            let mut changed = Vec::new();
            for view in page.rows {
                let (row, now) = (view.0.id(), kept(&view));
                let was = gone.remove(&row);
                if was.is_none_or(|was| was.1 != now.1) {
                    changed.push(view);
                }
                held.rows.insert(row, now);
            }
            let same = changed.is_empty() && gone.is_empty() && held.gaps == page.gaps;
            held.at = at;
            held.gaps.clone_from(&page.gaps);
            self.held = Some(held);
            if same {
                return Ok(Some(Frame::Quiet));
            }
            Ok(Some(Frame::Delta(SettledDelta {
                changed,
                removed: gone.into_values().map(|(id, _)| id).collect(),
                gaps: page.gaps,
            })))
        });
        self.changes.settle(answer)
    }
}
